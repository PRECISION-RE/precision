//! A store that records the table and key of every row its readers and writers return.

use std::ops::{Bound, ControlFlow};
use std::sync::{Arc, Mutex};

use precision_store::{
    CommitError, KeyValue, OpenError, PrefixSuccessorQuery, ReserveError, ReservedFill, Store,
    StoreError, StoreRead, StoreWriter, TableName, VisitOutcome,
};
use precision_store_redb::{RedbReader, RedbStore, RedbWriter};

/// Table and key of every row a counting reader or writer returned, in read order.
pub(super) type ReadKeys = Arc<Mutex<crate::common::RecordedRows>>;

/// Length of a namespace digest, the leading bytes of every header and item key.
pub(super) const NAMESPACE_DIGEST_LENGTH: usize = 32;

/// Length of the namespace and immutable edition digests in an item key.
pub(super) const EDITION_SOURCE_KEY_LENGTH: usize = NAMESPACE_DIGEST_LENGTH * 2;

/// Kind tag of the claim rows of a namespace; the tag follows the edition source key.
pub(super) const CLAIM_KIND_TAG: u8 = 1;
/// Kind tag of the read rows of a namespace.
pub(super) const READ_KIND_TAG: u8 = 2;
/// Kind tag of the reference rows of a namespace.
pub(super) const REFERENCE_KIND_TAG: u8 = 3;
/// Kind tag of the return-read rows of a namespace.
pub(super) const RETURN_READ_KIND_TAG: u8 = 4;
/// Kind tag of the return-query rows of a namespace.
pub(super) const RETURN_QUERY_KIND_TAG: u8 = 5;
/// Kind tag of the refusal rows of a namespace.
pub(super) const REFUSAL_KIND_TAG: u8 = 6;

/// A store whose readers and writers record the key of every row they return.
pub(super) struct CountingStore {
    pub(super) inner: RedbStore,
    pub(super) read_keys: ReadKeys,
    /// Table and row count of every owned scan (`scan_from`, `scan_range`) the readers and writers answered.
    pub(super) owned_scans: OwnedScans,
    /// Table, key and length of every row returned by an owned read.
    pub(super) copied_rows: CopiedRows,
    /// The table whose borrowed reads fail with a busy store, while a name is set.
    pub(super) failing_table: FailingTable,
    /// Exact entry that makes a borrowed point read require a reopen.
    pub(super) reopen_on: ReopenRow,
    /// Borrowed reads fail in this table after the next successful commit.
    pub(super) fail_visits_after_commit: FailingTable,
}

/// Table and number of rows copied out by each owned scan, in read order.
pub(super) type OwnedScans = Arc<Mutex<Vec<(String, usize)>>>;

/// Table, key and value length of each row returned by an owned read, in read order.
pub(super) type CopiedRows = Arc<Mutex<Vec<(String, Vec<u8>, usize)>>>;

/// The name of the table whose visits fail, shared by the store and its readers and writers.
pub(super) type FailingTable = Arc<Mutex<Option<String>>>;

/// An optional point-read fault shared by the test and the live store.
pub(super) type ReopenRow = Arc<Mutex<Option<(TableName<'static>, Vec<u8>)>>>;

pub(super) struct CountingReader {
    inner: RedbReader,
    read_keys: ReadKeys,
    owned_scans: OwnedScans,
    copied_rows: CopiedRows,
    failing_table: FailingTable,
    reopen_on: ReopenRow,
}

pub(super) struct CountingWriter {
    inner: RedbWriter,
    read_keys: ReadKeys,
    owned_scans: OwnedScans,
    copied_rows: CopiedRows,
    failing_table: FailingTable,
    reopen_on: ReopenRow,
    fail_visits_after_commit: FailingTable,
}

fn record<'entry>(
    read_keys: &ReadKeys,
    table: TableName<'_>,
    keys: impl Iterator<Item = &'entry [u8]>,
) -> Result<(), StoreError> {
    let mut recorded = read_keys.lock().unwrap();
    for key in keys {
        recorded.record(table, key)?;
    }
    Ok(())
}

fn counted_visit(
    read_keys: &ReadKeys,
    failing_table: &FailingTable,
    table: TableName<'_>,
    visitor: &mut precision_store::EntryVisitor<'_>,
    read: impl FnOnce(&mut precision_store::EntryVisitor<'_>) -> Result<VisitOutcome, StoreError>,
) -> Result<VisitOutcome, StoreError> {
    if failing_table.lock().unwrap().as_deref() == Some(table.as_str()) {
        return Err(StoreError::Busy);
    }
    let mut failure = None;
    let outcome = read(&mut |key, value| {
        if failure.is_some() {
            return ControlFlow::Break(());
        }
        if let Err(source) = record(read_keys, table, std::iter::once(key)) {
            failure = Some(source);
            return ControlFlow::Break(());
        }
        visitor(key, value)
    });
    match failure {
        Some(source) => Err(source),
        None => outcome,
    }
}

struct CountedPrefixQuery<'call> {
    recorded: &'call ReadKeys,
    table: TableName<'call>,
    query: &'call mut dyn PrefixSuccessorQuery,
    failure: Option<StoreError>,
}

impl PrefixSuccessorQuery for CountedPrefixQuery<'_> {
    fn previous_key(&self) -> Option<&[u8]> {
        self.query.previous_key()
    }

    fn found(&mut self, key: &[u8], value: &[u8]) {
        if self.failure.is_some() {
            return;
        }
        match record(self.recorded, self.table, std::iter::once(key)) {
            Ok(()) => self.query.found(key, value),
            Err(source) => self.failure = Some(source),
        }
    }
}

macro_rules! counting_reads {
    ($counting:ident) => {
        impl StoreRead for $counting {
            fn supports_prefix_successors(&self) -> bool {
                self.inner.supports_prefix_successors()
            }

            fn visit(
                &self,
                table: TableName<'_>,
                key: &[u8],
                visitor: &mut precision_store::EntryVisitor<'_>,
            ) -> Result<VisitOutcome, StoreError> {
                if self
                    .reopen_on
                    .lock()
                    .unwrap()
                    .as_ref()
                    .is_some_and(|(target, row)| {
                        target.as_str() == table.as_str() && row.as_slice() == key
                    })
                {
                    return Err(StoreError::ReopenRequired);
                }
                counted_visit(
                    &self.read_keys,
                    &self.failing_table,
                    table,
                    visitor,
                    |observed| self.inner.visit(table, key, observed),
                )
            }

            fn visit_range(
                &self,
                table: TableName<'_>,
                start: Bound<&[u8]>,
                end: Bound<&[u8]>,
                visitor: &mut precision_store::EntryVisitor<'_>,
            ) -> Result<VisitOutcome, StoreError> {
                counted_visit(
                    &self.read_keys,
                    &self.failing_table,
                    table,
                    visitor,
                    |observed| self.inner.visit_range(table, start, end, observed),
                )
            }

            fn visit_last(
                &self,
                table: TableName<'_>,
                visitor: &mut precision_store::EntryVisitor<'_>,
            ) -> Result<VisitOutcome, StoreError> {
                counted_visit(
                    &self.read_keys,
                    &self.failing_table,
                    table,
                    visitor,
                    |observed| self.inner.visit_last(table, observed),
                )
            }

            fn get(&self, table: TableName<'_>, key: &[u8]) -> Result<Option<Vec<u8>>, StoreError> {
                let value = self.inner.get(table, key)?;
                if let Some(copied) = &value {
                    self.copied_rows.lock().unwrap().push((
                        table.as_str().to_owned(),
                        key.to_vec(),
                        copied.len(),
                    ));
                }
                if value.is_some() {
                    record(&self.read_keys, table, std::iter::once(key))?;
                }
                Ok(value)
            }

            fn scan_from(
                &self,
                table: TableName<'_>,
                start: &[u8],
                limit: usize,
            ) -> Result<Vec<KeyValue>, StoreError> {
                let entries = self.inner.scan_from(table, start, limit)?;
                self.owned_scans
                    .lock()
                    .unwrap()
                    .push((table.as_str().to_owned(), entries.len()));
                self.copied_rows
                    .lock()
                    .unwrap()
                    .extend(entries.iter().map(|entry| {
                        (
                            table.as_str().to_owned(),
                            entry.key().to_vec(),
                            entry.value().len(),
                        )
                    }));
                record(&self.read_keys, table, entries.iter().map(KeyValue::key))?;
                Ok(entries)
            }

            fn scan_range(
                &self,
                table: TableName<'_>,
                start: &[u8],
                end: &[u8],
                limit: usize,
            ) -> Result<Vec<KeyValue>, StoreError> {
                let entries = self.inner.scan_range(table, start, end, limit)?;
                self.owned_scans
                    .lock()
                    .unwrap()
                    .push((table.as_str().to_owned(), entries.len()));
                self.copied_rows
                    .lock()
                    .unwrap()
                    .extend(entries.iter().map(|entry| {
                        (
                            table.as_str().to_owned(),
                            entry.key().to_vec(),
                            entry.value().len(),
                        )
                    }));
                record(&self.read_keys, table, entries.iter().map(KeyValue::key))?;
                Ok(entries)
            }

            fn last(&self, table: TableName<'_>) -> Result<Option<KeyValue>, StoreError> {
                let entry = self.inner.last(table)?;
                if let Some(entry) = &entry {
                    self.copied_rows.lock().unwrap().push((
                        table.as_str().to_owned(),
                        entry.key().to_vec(),
                        entry.value().len(),
                    ));
                    record(&self.read_keys, table, std::iter::once(entry.key()))?;
                }
                Ok(entry)
            }

            fn visit_table_metadata(
                &self,
                visitor: &mut precision_store::TableMetadataVisitor<'_>,
            ) -> Result<VisitOutcome, StoreError> {
                self.inner.visit_table_metadata(visitor)
            }

            fn inspect_table(
                &self,
                table: TableName<'_>,
            ) -> Result<precision_store::TableInspection, StoreError> {
                self.inner.inspect_table(table)
            }
            fn visit_prefix_successor(
                &self,
                table: TableName<'_>,
                prefix: &[u8],
                query: &mut dyn PrefixSuccessorQuery,
            ) -> Option<Result<VisitOutcome, StoreError>> {
                if self.failing_table.lock().unwrap().as_deref() == Some(table.as_str()) {
                    return Some(Err(StoreError::Busy));
                }
                let mut counted = CountedPrefixQuery {
                    recorded: &self.read_keys,
                    table,
                    query,
                    failure: None,
                };
                let result = self
                    .inner
                    .visit_prefix_successor(table, prefix, &mut counted)?;
                Some(match counted.failure {
                    Some(source) => Err(source),
                    None => result,
                })
            }
        }
    };
}

counting_reads!(CountingReader);
counting_reads!(CountingWriter);

#[test]
fn guarded_reads_keep_counting_reader_and_writer_observations() {
    let directory = tempfile::tempdir().unwrap();
    let store = CountingStore::open(&directory.path().join("counting.redb")).unwrap();
    let table = TableName::new("guarded-counting").unwrap();
    let mut writer = store.write().unwrap();
    writer.put(table, b"a", b"payload").unwrap();
    writer.commit().unwrap();
    let reader = store.read().unwrap();
    reader
        .visit(table, b"a", &mut |_, _| ControlFlow::Continue(()))
        .unwrap();
    let writer = store.write().unwrap();
    writer
        .visit_range(table, Bound::Unbounded, Bound::Unbounded, &mut |_, _| {
            ControlFlow::Break(())
        })
        .unwrap();
    reader
        .visit_last(table, &mut |_, _| ControlFlow::Continue(()))
        .unwrap();
    reader
        .visit(table, b"missing", &mut |_, _| {
            panic!("missing row is never visited")
        })
        .unwrap();
    assert_eq!(
        &**store.read_keys.lock().unwrap(),
        vec![(table.as_str().to_owned(), b"a".to_vec()); 3].as_slice()
    );
}

impl Store for CountingStore {
    type Reader = CountingReader;
    type Writer = CountingWriter;

    fn open(path: &std::path::Path) -> Result<Self, OpenError> {
        Ok(Self {
            inner: RedbStore::open(path)?,
            read_keys: Arc::new(Mutex::new(crate::common::RecordedRows::default())),
            owned_scans: Arc::default(),
            copied_rows: Arc::default(),
            failing_table: Arc::default(),
            reopen_on: Arc::default(),
            fail_visits_after_commit: Arc::default(),
        })
    }

    fn read(&self) -> Result<Self::Reader, StoreError> {
        Ok(CountingReader {
            inner: self.inner.read()?,
            read_keys: self.read_keys.clone(),
            owned_scans: self.owned_scans.clone(),
            copied_rows: self.copied_rows.clone(),
            failing_table: self.failing_table.clone(),
            reopen_on: self.reopen_on.clone(),
        })
    }

    fn write(&self) -> Result<Self::Writer, StoreError> {
        Ok(CountingWriter {
            inner: self.inner.write()?,
            read_keys: self.read_keys.clone(),
            owned_scans: self.owned_scans.clone(),
            copied_rows: self.copied_rows.clone(),
            failing_table: self.failing_table.clone(),
            reopen_on: self.reopen_on.clone(),
            fail_visits_after_commit: self.fail_visits_after_commit.clone(),
        })
    }
}

impl StoreWriter for CountingWriter {
    fn put(&mut self, table: TableName<'_>, key: &[u8], value: &[u8]) -> Result<(), StoreError> {
        self.inner.put(table, key, value)
    }

    fn delete(&mut self, table: TableName<'_>, key: &[u8]) -> Result<(), StoreError> {
        self.inner.delete(table, key)
    }

    fn drop_table(&mut self, table: TableName<'_>) -> Result<(), StoreError> {
        self.inner.drop_table(table)
    }

    fn reserve<E: std::error::Error + 'static>(
        &mut self,
        table: TableName<'_>,
        key: &[u8],
        length: usize,
        emit: impl FnOnce(&mut ReservedFill<'_>) -> Result<std::ops::ControlFlow<()>, E>,
    ) -> Result<std::ops::ControlFlow<()>, ReserveError<E>> {
        self.inner.reserve(table, key, length, emit)
    }

    fn commit(self) -> Result<(), CommitError> {
        self.inner.commit()?;
        if let Some(table) = self.fail_visits_after_commit.lock().unwrap().take() {
            *self.failing_table.lock().unwrap() = Some(table);
        }
        Ok(())
    }
}

/// Table names of the derived rows that a namespace owns.
pub(super) fn namespace_tables() -> [TableName<'static>; 4] {
    [
        TableName::new("derived-namespaces-g1").unwrap(),
        TableName::new("derived-items-g1").unwrap(),
        TableName::new("derived-owners-g1").unwrap(),
        TableName::new("derived-elements-g1").unwrap(),
    ]
}

/// Whether any row of `table` was returned since the last clear.
pub(super) fn any_row_read(read_keys: &ReadKeys, table: TableName<'_>) -> bool {
    read_keys
        .lock()
        .unwrap()
        .iter()
        .any(|(read_table, _)| read_table.as_str() == table.as_str())
}

/// Whether the row of `table` under exactly `key` was returned since the last clear.
pub(super) fn row_read(read_keys: &ReadKeys, table: TableName<'_>, key: &[u8]) -> bool {
    read_keys
        .lock()
        .unwrap()
        .iter()
        .any(|(read_table, read_key)| {
            read_table.as_str() == table.as_str() && read_key.as_slice() == key
        })
}

/// Kind tags of the item rows below `namespace_digest` returned since the last clear, sorted and unique.
pub(super) fn item_kind_tags_read(read_keys: &ReadKeys, namespace_digest: &[u8]) -> Vec<u8> {
    let recorded = read_keys.lock().unwrap();
    item_kind_tags(
        recorded
            .iter()
            .filter(|(table, _)| table.as_str() == "derived-items-g1")
            .map(|(_, key)| key.as_slice()),
        namespace_digest,
    )
}

/// Kind tags of item rows returned by owned backend reads.
pub(super) fn item_kind_tags_copied(copied: &CopiedRows, namespace_digest: &[u8]) -> Vec<u8> {
    let recorded = copied.lock().unwrap();
    item_kind_tags(
        recorded
            .iter()
            .filter(|(table, _, _)| table == "derived-items-g1")
            .map(|(_, key, _)| key.as_slice()),
        namespace_digest,
    )
}

/// Kind tags of item values materialized into catalogue results.
pub(super) fn item_kind_tags_materialized(keys: &[Vec<u8>], namespace_digest: &[u8]) -> Vec<u8> {
    item_kind_tags(keys.iter().map(Vec::as_slice), namespace_digest)
}

fn item_kind_tags<'a>(keys: impl Iterator<Item = &'a [u8]>, namespace_digest: &[u8]) -> Vec<u8> {
    let mut tags: Vec<u8> = keys
        .filter(|key| key.starts_with(namespace_digest))
        .map(|key| {
            let tag = *key
                .get(EDITION_SOURCE_KEY_LENGTH)
                .expect("item key has its complete source and kind");
            let suffix = match tag {
                CLAIM_KIND_TAG => NAMESPACE_DIGEST_LENGTH,
                READ_KIND_TAG
                | REFERENCE_KIND_TAG
                | RETURN_READ_KIND_TAG
                | RETURN_QUERY_KIND_TAG
                | REFUSAL_KIND_TAG => size_of::<u64>(),
                _ => panic!("unknown item kind {tag}"),
            };
            assert_eq!(
                key.len(),
                EDITION_SOURCE_KEY_LENGTH + size_of::<u8>() + suffix
            );
            tag
        })
        .collect();
    tags.sort_unstable();
    tags.dedup();
    tags
}
#[test]
fn dynamic_observations_are_owned_and_metadata_preserves_scoped_stop() {
    let directory = tempfile::tempdir().unwrap();
    let store = CountingStore::open(&directory.path().join("dynamic-counting.redb")).unwrap();
    {
        let dynamic = String::from("dynamic-counted");
        let table = TableName::new(&dynamic).unwrap();
        let mut writer = store.write().unwrap();
        writer.put(table, b"a", b"payload").unwrap();
        assert_eq!(
            writer
                .visit_table_metadata(&mut |raw| {
                    assert!(raw.name_bytes().len() <= dynamic.len());
                    assert_eq!(raw.validate().unwrap().name, table);
                    assert!(matches!(writer.get(table, b"a"), Err(StoreError::Busy)));
                    ControlFlow::Break(())
                })
                .unwrap(),
            VisitOutcome::Stopped
        );
        writer
            .visit(table, b"a", &mut |_, _| ControlFlow::Break(()))
            .unwrap();
        writer.commit().unwrap();
        let reader = store.read().unwrap();
        let erased: &dyn StoreRead = &reader;
        assert_eq!(
            erased
                .visit_table_metadata(&mut |_| ControlFlow::Break(()))
                .unwrap(),
            VisitOutcome::Stopped
        );
        erased
            .visit(table, b"a", &mut |_, _| ControlFlow::Break(()))
            .unwrap();
    }
    let recorded = store.read_keys.lock().unwrap();
    assert_eq!(recorded.len(), 2);
    assert!(
        recorded
            .iter()
            .all(|(name, key)| name == "dynamic-counted" && key == b"a")
    );
}

#[test]
fn counting_admission_preserves_first_typed_cause_before_the_caller_runs() {
    let directory = tempfile::tempdir().unwrap();
    let store = CountingStore::open(&directory.path().join("refused-counting.redb")).unwrap();
    let table = precision_store::table_name!("counting-refusal");
    let mut writer = store.write().unwrap();
    writer.put(table, b"a", b"payload").unwrap();
    *store.read_keys.lock().unwrap() = crate::common::RecordedRows::with_bounds(
        precision_resource_bounds::ResourceBounds::builder()
            .pass_memory_bytes(0)
            .build(),
    );
    let error = writer
        .visit_range(table, Bound::Unbounded, Bound::Unbounded, &mut |_, _| {
            panic!("unadmitted observation cannot reach the caller")
        })
        .unwrap_err();
    let StoreError::Backend(source) = error else {
        panic!("typed source required")
    };
    assert!(
        std::error::Error::source(&source)
            .unwrap()
            .is::<precision_resource_bounds::ResourceBoundError>()
    );
    assert_eq!(store.read_keys.lock().unwrap().len(), 0);
    writer.commit().unwrap();
}

#[test]
fn counting_writer_preserves_emitter_failure_and_rollback_refusal() {
    let directory = tempfile::tempdir().unwrap();
    let store = CountingStore::open(&directory.path().join("counting-reserve.redb")).unwrap();
    let table = precision_store::table_name!("counted-reserve");
    let mut writer = store.write().unwrap();
    let failure = writer
        .reserve(table, b"a", 2, |fill| {
            std::io::Write::write_all(fill, b"x")?;
            Err::<std::ops::ControlFlow<()>, _>(std::io::Error::new(
                std::io::ErrorKind::UnexpectedEof,
                String::from_utf8(vec![0xff]).unwrap_err(),
            ))
        })
        .unwrap_err();
    let ReserveError::Emitter(source) = failure else {
        panic!("the original counted emitter cause must survive");
    };
    assert_eq!(source.kind(), std::io::ErrorKind::UnexpectedEof);
    assert_eq!(
        source
            .get_ref()
            .unwrap()
            .downcast_ref::<std::string::FromUtf8Error>()
            .unwrap()
            .as_bytes(),
        &[0xff]
    );
    assert!(matches!(
        writer.commit(),
        Err(CommitError::IncompleteReservation)
    ));
    assert_eq!(store.read().unwrap().get(table, b"a").unwrap(), None);
}

#[test]
fn counting_name_admission_reaches_the_name_charge_on_both_views() {
    for writer_view in [false, true] {
        crate::common::assert_name_charge_boundary(|bounds, name, key| {
            let directory = tempfile::tempdir().unwrap();
            let store = CountingStore::open(&directory.path().join("name-counting.redb")).unwrap();
            let table = TableName::new(name).unwrap();
            let mut seed = store.write().unwrap();
            seed.put(table, key, b"value").unwrap();
            seed.commit().unwrap();
            let observed = Arc::clone(&store.read_keys);
            *observed.lock().unwrap() = crate::common::RecordedRows::with_bounds(bounds);
            let mut visits = 0;
            let mut visitor = |_: &[u8], _: &[u8]| {
                visits += 1;
                ControlFlow::Continue(())
            };
            let result = if writer_view {
                store.write().unwrap().visit(table, key, &mut visitor)
            } else {
                store.read().unwrap().visit(table, key, &mut visitor)
            };
            assert_eq!(visits, usize::from(result.is_ok()));
            drop(store);
            let rows = Arc::try_unwrap(observed).unwrap().into_inner().unwrap();
            (result.map(|_| ()), rows)
        });
    }
}

#[test]
fn counting_writer_unwind_poison_refuses_every_entrance_and_rolls_back() {
    for metadata in [false, true] {
        let directory = tempfile::tempdir().unwrap();
        let store = CountingStore::open(&directory.path().join("unwind-counting.redb")).unwrap();
        let table = precision_store::table_name!("unwind-counted");
        let mut writer = store.write().unwrap();
        writer.put(table, b"key", b"staged").unwrap();
        assert!(
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                if metadata {
                    writer.visit_table_metadata(&mut |_| panic!("counted metadata unwind"))
                } else {
                    writer.visit(table, b"key", &mut |_, _| panic!("counted row unwind"))
                }
            }))
            .is_err()
        );
        assert!(matches!(
            writer.get(table, b"key"),
            Err(StoreError::TransactionLockPoisoned)
        ));
        assert!(matches!(
            writer.visit_table_metadata(&mut |_| panic!("poisoned metadata must not run")),
            Err(StoreError::TransactionLockPoisoned)
        ));
        assert!(matches!(
            writer.put(table, b"key", b"later"),
            Err(StoreError::TransactionLockPoisoned)
        ));
        assert!(matches!(
            writer.reserve(table, b"key", 0, |_| Ok::<_, std::io::Error>(
                std::ops::ControlFlow::Continue(())
            )),
            Err(ReserveError::Store(StoreError::TransactionLockPoisoned))
        ));
        assert!(matches!(
            writer.commit(),
            Err(CommitError::TransactionLockPoisoned)
        ));
        assert_eq!(store.read().unwrap().get(table, b"key").unwrap(), None);
        let mut fresh = store.write().unwrap();
        fresh.put(table, b"key", b"healthy").unwrap();
        fresh.commit().unwrap();
        assert_eq!(
            store.read().unwrap().get(table, b"key").unwrap(),
            Some(b"healthy".to_vec())
        );
    }
}

#[test]
fn counting_reader_remains_usable_after_row_and_metadata_unwind() {
    let directory = tempfile::tempdir().unwrap();
    let store = CountingStore::open(&directory.path().join("reader-counting.redb")).unwrap();
    let table = precision_store::table_name!("snapshot-counted");
    let mut writer = store.write().unwrap();
    writer.put(table, b"key", b"kept").unwrap();
    writer.commit().unwrap();
    let reader = store.read().unwrap();
    for metadata in [false, true] {
        assert!(
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                if metadata {
                    reader.visit_table_metadata(&mut |_| panic!("counted snapshot metadata unwind"))
                } else {
                    reader.visit(table, b"key", &mut |_, _| {
                        panic!("counted snapshot row unwind")
                    })
                }
            }))
            .is_err()
        );
        assert_eq!(reader.get(table, b"key").unwrap(), Some(b"kept".to_vec()));
        assert_eq!(
            reader
                .visit_table_metadata(&mut |_| ControlFlow::Break(()))
                .unwrap(),
            VisitOutcome::Stopped
        );
    }
}
