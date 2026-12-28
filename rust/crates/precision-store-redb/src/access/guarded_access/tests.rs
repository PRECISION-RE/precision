use super::*;
use crate::RedbStore;
use crate::access::owned_copy::{copied_bytes, reset_copied_bytes};
use precision_store::{PrefixSuccessorQuery, Store, StoreRead, StoreWriter, TableName};

mod failing_table;

const TABLE: TableName<'static> = precision_store::table_name!("guarded");

fn open() -> (tempfile::TempDir, RedbStore) {
    let directory = tempfile::tempdir().unwrap();
    let store = RedbStore::open(&directory.path().join("state.redb")).unwrap();
    (directory, store)
}

fn seed(store: &RedbStore) {
    let mut writer = store.write().unwrap();
    for (key, value) in [
        (b"a/a", b"first".as_slice()),
        (b"a/b", b"second".as_slice()),
        (b"b/a", b"unrelated".as_slice()),
    ] {
        writer.put(TABLE, key, value).unwrap();
    }
    writer.commit().unwrap();
}

#[test]
fn prefix_successor_replaces_the_resume_key_within_its_exact_range() {
    #[derive(Default)]
    struct Query {
        previous: Option<[u8; 3]>,
        visited: usize,
    }

    impl PrefixSuccessorQuery for Query {
        fn previous_key(&self) -> Option<&[u8]> {
            self.previous.as_ref().map(<[u8; 3]>::as_slice)
        }

        fn found(&mut self, key: &[u8], _value: &[u8]) {
            self.previous = Some(key.try_into().unwrap());
            self.visited += 1;
        }
    }

    let (_directory, store) = open();
    seed(&store);
    let snapshot = store.read().unwrap();
    let mut writer = store.write().unwrap();
    writer.put(TABLE, b"a/c", b"staged").unwrap();

    for (reader, staged) in [(&snapshot as &dyn StoreRead, false), (&writer, true)] {
        assert!(reader.supports_prefix_successors());
        let mut query = Query::default();
        for expected in [b"a/a", b"a/b"] {
            let result = reader
                .visit_prefix_successor(TABLE, b"a/", &mut query)
                .unwrap()
                .unwrap();
            assert_eq!(result, VisitOutcome::Stopped);
            assert_eq!(query.previous.as_ref(), Some(expected));
        }
        if staged {
            let result = reader
                .visit_prefix_successor(TABLE, b"a/", &mut query)
                .unwrap()
                .unwrap();
            assert_eq!(result, VisitOutcome::Stopped);
            assert_eq!(query.previous.as_ref(), Some(b"a/c"));
        }
        let result = reader
            .visit_prefix_successor(TABLE, b"a/", &mut query)
            .unwrap()
            .unwrap();
        assert_eq!(result, VisitOutcome::Exhausted);
        assert_eq!(query.visited, 2 + usize::from(staged));

        query.previous = Some(*b"0/a");
        let result = reader
            .visit_prefix_successor(TABLE, b"a/", &mut query)
            .unwrap()
            .unwrap();
        assert_eq!(result, VisitOutcome::Stopped);
        assert_eq!(query.previous.as_ref(), Some(b"a/a"));

        query.previous = Some(*b"b/a");
        let result = reader
            .visit_prefix_successor(TABLE, b"a/", &mut query)
            .unwrap()
            .unwrap();
        assert_eq!(result, VisitOutcome::Exhausted);
        assert_eq!(query.visited, 3 + usize::from(staged));
    }
}

#[test]
fn object_safe_ranges_stop_and_resume_with_exact_boundaries() {
    let (_directory, store) = open();
    seed(&store);
    let reader = store.read().unwrap();
    let erased: &dyn StoreRead = &reader;
    let mut keys = Vec::new();
    let outcome = erased
        .visit_range(
            TABLE,
            Bound::Included(b"a/"),
            Bound::Excluded(b"b"),
            &mut |key, _| {
                keys.push(key.to_vec());
                ControlFlow::Break(())
            },
        )
        .unwrap();
    assert_eq!(outcome, VisitOutcome::Stopped);
    assert_eq!(keys, [b"a/a".to_vec()]);
    let after = keys[0].clone();
    let outcome = erased
        .visit_range(
            TABLE,
            Bound::Excluded(&after),
            Bound::Excluded(b"b"),
            &mut |key, _| {
                keys.push(key.to_vec());
                ControlFlow::Continue(())
            },
        )
        .unwrap();
    assert_eq!(outcome, VisitOutcome::Exhausted);
    assert_eq!(keys, [b"a/a".to_vec(), b"a/b".to_vec()]);
    for (start, end) in [
        (
            Bound::Included(b"z".as_slice()),
            Bound::Included(b"a".as_slice()),
        ),
        (
            Bound::Excluded(b"a/a".as_slice()),
            Bound::Included(b"a/a".as_slice()),
        ),
    ] {
        assert_eq!(
            erased
                .visit_range(TABLE, start, end, &mut |_, _| panic!(
                    "empty range has no callback"
                ))
                .unwrap(),
            VisitOutcome::Exhausted
        );
    }
}

#[test]
fn absence_empty_ranges_and_greatest_entry_are_distinct() {
    let (_directory, store) = open();
    let reader = store.read().unwrap();
    assert_eq!(
        reader
            .visit(TABLE, b"missing", &mut |_, _| panic!(
                "absent entry has no callback"
            ))
            .unwrap(),
        VisitOutcome::Absent
    );
    assert_eq!(
        reader
            .visit_last(TABLE, &mut |_, _| panic!("empty table has no callback"))
            .unwrap(),
        VisitOutcome::Absent
    );
    assert_eq!(
        reader
            .visit_range(
                TABLE,
                Bound::Unbounded,
                Bound::Unbounded,
                &mut |_, _| panic!("missing table has no callback")
            )
            .unwrap(),
        VisitOutcome::Exhausted
    );
    seed(&store);
    let latest = store.read().unwrap();
    let mut last = None;
    assert_eq!(
        latest
            .visit_last(TABLE, &mut |key, value| {
                last = Some((key.to_vec(), value.to_vec()));
                ControlFlow::Continue(())
            })
            .unwrap(),
        VisitOutcome::Exhausted
    );
    assert_eq!(last, Some((b"b/a".to_vec(), b"unrelated".to_vec())));
}

#[test]
fn writer_staged_visibility_and_guard_release_preserve_reader_snapshots() {
    let (_directory, store) = open();
    seed(&store);
    let snapshot = store.read().unwrap();
    let mut writer = store.write().unwrap();
    writer.put(TABLE, b"a/a", b"changed").unwrap();
    assert_eq!(
        writer
            .visit(TABLE, b"a/a", &mut |_, value| {
                assert_eq!(value, b"changed");
                ControlFlow::Continue(())
            })
            .unwrap(),
        VisitOutcome::Exhausted
    );
    writer.put(TABLE, b"a/b", b"next").unwrap();
    writer
        .visit_range(TABLE, Bound::Unbounded, Bound::Unbounded, &mut |_, _| {
            ControlFlow::Break(())
        })
        .unwrap();
    writer.delete(TABLE, b"a/b").unwrap();
    writer
        .visit_last(TABLE, &mut |_, _| ControlFlow::Continue(()))
        .unwrap();
    writer.put(TABLE, b"z", b"after last guard").unwrap();
    writer.commit().unwrap();
    snapshot
        .visit(TABLE, b"a/a", &mut |_, value| {
            assert_eq!(value, b"first");
            ControlFlow::Continue(())
        })
        .unwrap();
    store
        .read()
        .unwrap()
        .visit(TABLE, b"a/a", &mut |_, value| {
            assert_eq!(value, b"changed");
            ControlFlow::Continue(())
        })
        .unwrap();
}

#[test]
fn huge_values_are_borrowed_without_owned_result_copies_before_caller_admission() {
    let (_directory, store) = open();
    let payload = vec![7; 2 * 1024 * 1024];
    let mut writer = store.write().unwrap();
    writer.put(TABLE, b"a", &payload).unwrap();
    writer.put(TABLE, b"b", &payload).unwrap();
    writer.commit().unwrap();
    let reader = store.read().unwrap();
    reset_copied_bytes();
    let mut completion: std::io::Result<()> = Ok(());
    let mut maximum_callback_bytes = 0;
    assert_eq!(
        reader
            .visit(TABLE, b"a", &mut |key, value| {
                maximum_callback_bytes = maximum_callback_bytes.max(key.len() + value.len());
                if value.len() > 1024 {
                    completion = Err(std::io::Error::from(std::io::ErrorKind::OutOfMemory));
                    return ControlFlow::Break(());
                }
                ControlFlow::Continue(())
            })
            .unwrap(),
        VisitOutcome::Stopped
    );
    assert_eq!(
        completion.unwrap_err().kind(),
        std::io::ErrorKind::OutOfMemory
    );
    let mut visited = 0;
    reader
        .visit_range(
            TABLE,
            Bound::Unbounded,
            Bound::Unbounded,
            &mut |key, value| {
                visited += 1;
                maximum_callback_bytes = maximum_callback_bytes.max(key.len() + value.len());
                ControlFlow::Continue(())
            },
        )
        .unwrap();
    reader
        .visit_last(TABLE, &mut |_, value| {
            assert_eq!(value.len(), payload.len());
            ControlFlow::Continue(())
        })
        .unwrap();
    assert_eq!(visited, 2);
    assert_eq!(maximum_callback_bytes, payload.len() + 1);
    assert_eq!(copied_bytes(), 0);
    let owned = reader.get(TABLE, b"a").unwrap().unwrap();
    assert_eq!(owned.len(), payload.len());
    assert_eq!(copied_bytes(), payload.len());
}

#[test]
fn backend_failures_preserve_their_sources_without_invoking_the_visitor() {
    use std::error::Error;
    let table = failing_table::FailingTable;
    let mut visitor = |_: &[u8], _: &[u8]| panic!("backend failure precedes visitation");
    for outcome in [
        visit_in(&table, b"a", &mut visitor),
        visit_range_in(&table, Bound::Unbounded, Bound::Unbounded, &mut visitor),
        visit_last_in(&table, &mut visitor),
    ] {
        let StoreError::Backend(source) = outcome.unwrap_err() else {
            panic!("backend source must remain typed")
        };
        let Some(redb::StorageError::Io(cause)) = source
            .source()
            .unwrap()
            .downcast_ref::<redb::StorageError>()
        else {
            panic!("redb storage error remains in the chain")
        };
        assert_eq!(cause.kind(), std::io::ErrorKind::Interrupted);
    }
}
