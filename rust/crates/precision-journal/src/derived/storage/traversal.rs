//! Bounded traversal of a table: borrowed through the store's range visitor, copied one page at a time.
//!
//! A page holds at most [`TRAVERSAL_PAGE_BYTES`] of copied bytes, except that one row is always taken whole, so the
//! traversal always advances. The range visitor holds the backend guard and refuses nested access on a writer, so
//! the visitor of a traversal runs after the page is complete and may read and write the store freely. The first
//! key of the next page is the only thing carried between pages.
//!
//! Two traversals exist because two consumers exist: the one that needs a row's key and the length of its value
//! never copies a value, and the one that needs the value admits its length before the copy.

use std::ops::{Bound, ControlFlow};

#[cfg(test)]
use precision_store::KeyValue;
use precision_store::{StoreRead, TableName};

use super::keys;
use crate::JournalError;

/// Visits borrowed keys and values in one prefix without retaining a page.
///
/// The callback holds the backend guard and must not reenter the store.
/// Its first typed break or refusal wins over a subsequent backend result.
pub(crate) fn visit_borrowed_prefix<const N: usize, Stopped>(
    reader: &(impl StoreRead + ?Sized),
    table: TableName<'_>,
    prefix: &[u8; N],
    mut visit: impl FnMut(&[u8], &[u8]) -> Result<ControlFlow<Stopped>, JournalError>,
) -> Result<ControlFlow<Stopped>, JournalError> {
    let mut end = *prefix;
    let end = keys::prefix_end_in_place(&mut end).map_or(Bound::Unbounded, Bound::Excluded);
    let mut stopped: Option<Result<ControlFlow<Stopped>, JournalError>> = None;
    let backend =
        reader.visit_range(
            table,
            Bound::Included(prefix),
            end,
            &mut |key, value| match visit(key, value) {
                Ok(ControlFlow::Continue(())) => ControlFlow::Continue(()),
                outcome => {
                    stopped = Some(outcome);
                    ControlFlow::Break(())
                }
            },
        );
    if let Some(outcome) = stopped {
        return outcome;
    }
    backend?;
    Ok(ControlFlow::Continue(()))
}

/// Reply storage retained only after a borrowed row visitor stops.
pub(super) const fn borrowed_prefix_reply_bytes<Stopped>() -> usize {
    size_of::<Option<Result<ControlFlow<Stopped>, JournalError>>>()
}

/// Copied bytes after which a page ends: the granularity of the traversal, not a limit on any table.
pub(crate) const TRAVERSAL_PAGE_BYTES: usize = 64 * 1024;

/// Visits each row of `table` whose key is `start` or greater and below `end`, in key order, with its key and the
/// length of its value. No value is copied.
///
/// # Errors
///
/// The store error of a page, and the first error `visit` returns.
pub(crate) fn visit_shapes(
    reader: &(impl StoreRead + ?Sized),
    table: TableName<'_>,
    start: &[u8],
    end: Option<&[u8]>,
    mut visit: impl FnMut(&[u8], usize) -> Result<(), JournalError>,
) -> Result<(), JournalError> {
    let completed = visit_shapes_until(reader, table, start, end, |key, length| {
        visit(key, length).map(ControlFlow::<std::convert::Infallible>::Continue)
    })?;
    let _: () = complete(completed);
    Ok(())
}

/// Visits row shapes until the consumer returns its original break value.
pub(crate) fn visit_shapes_until<Stopped>(
    reader: &(impl StoreRead + ?Sized),
    table: TableName<'_>,
    start: &[u8],
    end: Option<&[u8]>,
    mut visit: impl FnMut(&[u8], usize) -> Result<ControlFlow<Stopped>, JournalError>,
) -> Result<ControlFlow<Stopped>, JournalError> {
    walk_until(
        reader,
        table,
        start,
        end,
        TRAVERSAL_PAGE_BYTES,
        |key, value| Ok(((key.to_vec(), value.len()), key.len())),
        |(key, length)| visit(&key, length),
    )
}

/// Visits each row of `table` whose key starts with `prefix`, in key order, with its key and the length of its value.
///
/// # Errors
///
/// The store error of a page, and the first error `visit` returns.
pub(crate) fn visit_prefix_shapes(
    reader: &(impl StoreRead + ?Sized),
    table: TableName<'_>,
    prefix: &[u8],
    visit: impl FnMut(&[u8], usize) -> Result<(), JournalError>,
) -> Result<(), JournalError> {
    let end = keys::prefix_end(prefix);
    visit_shapes(reader, table, prefix, end.as_deref(), visit)
}

/// Visits each row of `table` whose key starts with `prefix`, in key order, copying the value after `admit` accepted
/// its length.
///
/// # Errors
///
/// The store error of a page, the refusal of `admit`, and the first error `visit` returns.
#[cfg(test)]
fn visit_prefix_rows(
    reader: &(impl StoreRead + ?Sized),
    table: TableName<'_>,
    prefix: &[u8],
    admit: impl FnMut(usize) -> Result<(), JournalError>,
    mut visit: impl FnMut(KeyValue) -> Result<(), JournalError>,
) -> Result<(), JournalError> {
    let completed = visit_prefix_rows_until(reader, table, prefix, admit, |row| {
        visit(row).map(ControlFlow::<std::convert::Infallible>::Continue)
    })?;
    let () = complete(completed);
    Ok(())
}

/// Visits prefix rows until the consumer returns its original typed break value.
///
/// Backend guards end before callbacks; a break drops the remaining page and starts no later page.
///
/// # Errors
/// Original store, copied-value admission or consumer refusal.
#[cfg(test)]
fn visit_prefix_rows_until<Stopped>(
    reader: &(impl StoreRead + ?Sized),
    table: TableName<'_>,
    prefix: &[u8],
    mut admit: impl FnMut(usize) -> Result<(), JournalError>,
    visit: impl FnMut(KeyValue) -> Result<ControlFlow<Stopped>, JournalError>,
) -> Result<ControlFlow<Stopped>, JournalError> {
    let end = keys::prefix_end(prefix);
    walk_until(
        reader,
        table,
        prefix,
        end.as_deref(),
        TRAVERSAL_PAGE_BYTES,
        |key, value| {
            admit(value.len())?;
            Ok((
                KeyValue::new(key.to_vec(), value.to_vec()),
                key.len() + value.len(),
            ))
        },
        visit,
    )
}

/// Extracts a completed value when the callback cannot construct a break.
pub(super) fn complete<T>(flow: ControlFlow<std::convert::Infallible, T>) -> T {
    match flow {
        ControlFlow::Continue(value) => value,
        ControlFlow::Break(never) => match never {},
    }
}

/// Paged walk preserving a consumer's typed stop after releasing the backend guard.
fn walk_until<T, Stopped>(
    reader: &(impl StoreRead + ?Sized),
    table: TableName<'_>,
    start: &[u8],
    end: Option<&[u8]>,
    page_bytes: usize,
    mut make: impl FnMut(&[u8], &[u8]) -> Result<(T, usize), JournalError>,
    mut visit: impl FnMut(T) -> Result<ControlFlow<Stopped>, JournalError>,
) -> Result<ControlFlow<Stopped>, JournalError> {
    let mut from = start.to_vec();
    loop {
        let mut page = Vec::new();
        let mut bytes: usize = 0;
        let mut next: Option<Vec<u8>> = None;
        let mut failure: Option<JournalError> = None;
        reader.visit_range(
            table,
            Bound::Included(from.as_slice()),
            end.map_or(Bound::Unbounded, Bound::Excluded),
            &mut |key, value| {
                if !page.is_empty() && bytes >= page_bytes {
                    next = Some(key.to_vec());
                    return ControlFlow::Break(());
                }
                match make(key, value) {
                    Ok((item, cost)) => {
                        bytes = bytes.saturating_add(cost);
                        page.push(item);
                        ControlFlow::Continue(())
                    }
                    Err(error) => {
                        failure = Some(error);
                        ControlFlow::Break(())
                    }
                }
            },
        )?;
        if let Some(error) = failure {
            return Err(error);
        }
        for item in page {
            if let ControlFlow::Break(stopped) = visit(item)? {
                return Ok(ControlFlow::Break(stopped));
            }
        }
        match next {
            Some(key) => from = key,
            None => return Ok(ControlFlow::Continue(())),
        }
    }
}

#[cfg(test)]
mod tests {
    use precision_store::{Store, StoreWriter, TableName};
    use precision_store_redb::RedbStore;

    use super::{TRAVERSAL_PAGE_BYTES, visit_prefix_rows, visit_prefix_shapes, visit_shapes};
    use crate::JournalError;

    const ROWS: TableName<'static> = precision_store::table_name!("traversal-rows");

    /// Rows whose keys and values are each larger than a page share of the table, so both traversals need many pages.
    const VALUE_BYTES: usize = 4096;
    const KEY_PADDING: usize = 1024;
    const COUNT: usize = 100;

    fn filled() -> (tempfile::TempDir, RedbStore) {
        let directory = tempfile::tempdir().unwrap();
        let store = RedbStore::open(&directory.path().join("traversal.redb")).unwrap();
        let mut writer = store.write().unwrap();
        for index in 0..COUNT {
            let key = [
                b"row/".as_slice(),
                &u32::try_from(index).unwrap().to_be_bytes(),
                &[b'k'; KEY_PADDING],
            ]
            .concat();
            writer.put(ROWS, &key, &vec![7; VALUE_BYTES]).unwrap();
        }
        writer.put(ROWS, b"other", b"x").unwrap();
        writer.commit().unwrap();
        (directory, store)
    }

    #[test]
    fn a_typed_break_drops_the_page_without_visiting_more_rows_or_preparing_more_pages() {
        use precision_store::StoreRead;
        use std::ops::ControlFlow;

        let (_directory, store) = filled();
        for writing in [false, true] {
            let reader: Box<dyn StoreRead> = if writing {
                Box::new(store.write().unwrap())
            } else {
                Box::new(store.read().unwrap())
            };
            let mut admitted = 0;
            let mut delivered = 0;
            let stopped = super::visit_prefix_rows_until(
                &*reader,
                ROWS,
                b"row/",
                |_| {
                    admitted += 1;
                    Ok(())
                },
                |row| {
                    delivered += 1;
                    assert_eq!(reader.get(ROWS, b"other").unwrap().unwrap(), b"x");
                    Ok(ControlFlow::Break(row))
                },
            )
            .unwrap();
            let ControlFlow::Break(row) = stopped else {
                panic!("a break must not report completion")
            };
            assert_eq!(
                &row.key()[b"row/".len()..][..size_of::<u32>()],
                &0_u32.to_be_bytes()
            );
            assert_eq!(row.value(), &[7; VALUE_BYTES]);
            assert_eq!(delivered, 1);
            assert!(admitted > 1 && admitted < COUNT);
        }
    }

    #[test]
    fn a_traversal_longer_than_a_page_visits_every_row_once_in_key_order() {
        const { assert!(COUNT * KEY_PADDING > TRAVERSAL_PAGE_BYTES) };
        const { assert!(COUNT * VALUE_BYTES > 4 * TRAVERSAL_PAGE_BYTES) };
        let (_directory, store) = filled();
        let mut keys = Vec::new();
        let mut lengths = 0;
        visit_shapes(&store.read().unwrap(), ROWS, &[], None, |key, length| {
            keys.push(key.to_vec());
            lengths += length;
            Ok(())
        })
        .unwrap();
        assert_eq!(keys.len(), COUNT + 1);
        assert!(keys.is_sorted());
        assert_eq!(lengths, COUNT * VALUE_BYTES + 1);
    }

    #[test]
    fn a_prefix_traversal_stops_at_the_end_of_the_prefix() {
        let (_directory, store) = filled();
        let mut writer = store.write().unwrap();
        for key in [
            b"row0".as_slice(),
            b"edge/\xff".as_slice(),
            b"edge/\xff\x00".as_slice(),
            b"edge0".as_slice(),
        ] {
            writer.put(ROWS, key, b"x").unwrap();
        }
        writer.commit().unwrap();
        let mut seen = 0;
        visit_prefix_shapes(&store.read().unwrap(), ROWS, b"row/", |_, _| {
            seen += 1;
            Ok(())
        })
        .unwrap();
        assert_eq!(seen, COUNT);
        let mut borrowed = 0;
        let walked =
            super::visit_borrowed_prefix(&store.read().unwrap(), ROWS, b"row/", |key, _| {
                assert!(key.starts_with(b"row/"));
                borrowed += 1;
                Ok(std::ops::ControlFlow::<()>::Continue(()))
            })
            .unwrap();
        assert!(walked.is_continue());
        assert_eq!(borrowed, COUNT);
        let mut escaped = 0;
        let walked =
            super::visit_borrowed_prefix(&store.read().unwrap(), ROWS, b"edge/\xff", |key, _| {
                assert!(key.starts_with(b"edge/\xff"));
                escaped += 1;
                Ok(std::ops::ControlFlow::<()>::Continue(()))
            })
            .unwrap();
        assert!(walked.is_continue());
        assert_eq!(escaped, 2);
    }

    #[test]
    fn the_visitor_of_a_writer_traversal_may_write_the_store() {
        let (_directory, store) = filled();
        let mut writer = store.write().unwrap();
        let mut doomed = Vec::new();
        visit_prefix_shapes(&writer, ROWS, b"row/", |key, _| {
            doomed.push(key.to_vec());
            Ok(())
        })
        .unwrap();
        for key in &doomed {
            writer.delete(ROWS, key).unwrap();
        }
        let mut remaining = 0;
        visit_shapes(&writer, ROWS, &[], None, |_, _| {
            remaining += 1;
            Ok(())
        })
        .unwrap();
        assert_eq!(remaining, 1);
    }

    #[test]
    fn rows_are_copied_after_their_length_is_admitted_and_a_refusal_stops_the_traversal() {
        let (_directory, store) = filled();
        let mut copied = 0;
        visit_prefix_rows(
            &store.read().unwrap(),
            ROWS,
            &[],
            |length| {
                assert!(length <= VALUE_BYTES);
                Ok(())
            },
            |row| {
                assert!(row.value().len() <= VALUE_BYTES);
                copied += 1;
                Ok(())
            },
        )
        .unwrap();
        assert_eq!(copied, COUNT + 1);
        let mut admitted = 0;
        let refused = visit_prefix_rows(
            &store.read().unwrap(),
            ROWS,
            b"row/",
            |_| {
                admitted += 1;
                if admitted > 10 {
                    Err(JournalError::SequenceExhausted)
                } else {
                    Ok(())
                }
            },
            |_| Ok(()),
        )
        .unwrap_err();
        assert!(matches!(refused, JournalError::SequenceExhausted));
        assert_eq!(admitted, 11, "no value past the refused one was admitted");
    }

    #[test]
    fn a_failing_visitor_ends_the_traversal_with_its_error() {
        let (_directory, store) = filled();
        let mut seen = 0;
        let error = visit_shapes(&store.read().unwrap(), ROWS, &[], None, |_, _| {
            seen += 1;
            if seen == 3 {
                Err(JournalError::SequenceExhausted)
            } else {
                Ok(())
            }
        })
        .unwrap_err();
        assert!(matches!(error, JournalError::SequenceExhausted));
        assert_eq!(seen, 3);
    }
}
