use precision_clock::ManualClock;
use precision_store::{
    CommitError, KeyValue, ReserveError, ReservedFill, Store, StoreError, StoreRead, StoreWriter,
    TableInspection, TableName, VisitOutcome,
};
use precision_store_redb::RedbStore;
use std::{
    ops::{Bound, ControlFlow},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

pub(super) struct TimedWriter {
    pub inner: <RedbStore as Store>::Writer,
    pub clock: Arc<ManualClock>,
    pub delayed: Arc<AtomicBool>,
    pub during_payload: bool,
}

impl TimedWriter {
    fn advance_on_payload(&self, table: TableName<'_>) {
        if self.during_payload
            && table == precision_journal::constants::CACHE_RESULTS_TABLE
            && self.delayed.load(Ordering::SeqCst)
        {
            self.clock.advance(Duration::from_millis(4));
        }
    }
}

impl StoreRead for TimedWriter {
    fn visit(
        &self,
        table: TableName<'_>,
        key: &[u8],
        visitor: &mut precision_store::EntryVisitor<'_>,
    ) -> Result<VisitOutcome, StoreError> {
        self.inner.visit(table, key, &mut |key, value| {
            self.advance_on_payload(table);
            visitor(key, value)
        })
    }

    fn visit_range(
        &self,
        table: TableName<'_>,
        start: Bound<&[u8]>,
        end: Bound<&[u8]>,
        visitor: &mut precision_store::EntryVisitor<'_>,
    ) -> Result<VisitOutcome, StoreError> {
        self.inner
            .visit_range(table, start, end, &mut |key, value| {
                self.advance_on_payload(table);
                visitor(key, value)
            })
    }

    fn visit_last(
        &self,
        table: TableName<'_>,
        visitor: &mut precision_store::EntryVisitor<'_>,
    ) -> Result<VisitOutcome, StoreError> {
        self.inner.visit_last(table, &mut |key, value| {
            self.advance_on_payload(table);
            visitor(key, value)
        })
    }

    fn get(&self, table: TableName<'_>, key: &[u8]) -> Result<Option<Vec<u8>>, StoreError> {
        let payload = self.inner.get(table, key)?;
        if payload.is_some() {
            self.advance_on_payload(table);
        }
        Ok(payload)
    }
    fn scan_from(
        &self,
        table: TableName<'_>,
        start: &[u8],
        limit: usize,
    ) -> Result<Vec<KeyValue>, StoreError> {
        self.inner.scan_from(table, start, limit)
    }
    fn scan_range(
        &self,
        table: TableName<'_>,
        start: &[u8],
        end: &[u8],
        limit: usize,
    ) -> Result<Vec<KeyValue>, StoreError> {
        self.inner.scan_range(table, start, end, limit)
    }
    fn last(&self, table: TableName<'_>) -> Result<Option<KeyValue>, StoreError> {
        self.inner.last(table)
    }

    fn visit_table_metadata(
        &self,
        visitor: &mut precision_store::TableMetadataVisitor<'_>,
    ) -> Result<VisitOutcome, StoreError> {
        self.inner.visit_table_metadata(visitor)
    }
    fn inspect_table(&self, table: TableName<'_>) -> Result<TableInspection, StoreError> {
        self.inner.inspect_table(table)
    }
}

impl StoreWriter for TimedWriter {
    fn put(&mut self, table: TableName<'_>, key: &[u8], value: &[u8]) -> Result<(), StoreError> {
        self.inner.put(table, key, value)?;
        self.advance_on_payload(table);
        Ok(())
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
        if self.inner.reserve(table, key, length, emit)?.is_break() {
            return Ok(std::ops::ControlFlow::Break(()));
        }
        self.advance_on_payload(table);
        Ok(std::ops::ControlFlow::Continue(()))
    }
    fn commit(self) -> Result<(), CommitError> {
        self.inner.commit()
    }
}

#[test]
fn guarded_payload_reads_keep_the_timed_writer_deadline_injection() {
    use precision_clock::Clock;
    let directory = tempfile::tempdir().unwrap();
    let store = RedbStore::open(&directory.path().join("timed.redb")).unwrap();
    let clock = Arc::new(ManualClock::new());
    let delayed = Arc::new(AtomicBool::new(true));
    let mut writer = TimedWriter {
        inner: store.write().unwrap(),
        clock: Arc::clone(&clock),
        delayed: Arc::clone(&delayed),
        during_payload: true,
    };
    let table = precision_journal::constants::CACHE_RESULTS_TABLE;
    writer.put(table, b"a", b"payload").unwrap();
    let before = clock.now();
    writer
        .visit(table, b"a", &mut |_, _| ControlFlow::Continue(()))
        .unwrap();
    assert_eq!(clock.now().duration_since(before), Duration::from_millis(4));
    let before = clock.now();
    writer
        .visit_range(table, Bound::Unbounded, Bound::Unbounded, &mut |_, _| {
            ControlFlow::Break(())
        })
        .unwrap();
    assert_eq!(clock.now().duration_since(before), Duration::from_millis(4));
    let before = clock.now();
    writer
        .visit_last(table, &mut |_, _| ControlFlow::Continue(()))
        .unwrap();
    assert_eq!(clock.now().duration_since(before), Duration::from_millis(4));
    let before = clock.now();
    writer
        .visit(table, b"missing", &mut |_, _| {
            panic!("missing payload has no timing event")
        })
        .unwrap();
    assert_eq!(clock.now(), before);
    delayed.store(false, Ordering::SeqCst);
    writer
        .visit(table, b"a", &mut |_, _| ControlFlow::Continue(()))
        .unwrap();
    assert_eq!(clock.now(), before);
}

#[test]
fn metadata_does_not_inject_payload_time_and_unwind_still_refuses_commit() {
    use precision_clock::Clock;
    let directory = tempfile::tempdir().unwrap();
    let store = RedbStore::open(&directory.path().join("metadata-timed.redb")).unwrap();
    let clock = Arc::new(ManualClock::new());
    let mut writer = TimedWriter {
        inner: store.write().unwrap(),
        clock: Arc::clone(&clock),
        delayed: Arc::new(AtomicBool::new(true)),
        during_payload: true,
    };
    let table = precision_journal::constants::CACHE_RESULTS_TABLE;
    writer.put(table, b"key", b"value").unwrap();
    let before = clock.now();
    let erased: &dyn StoreRead = &writer;
    assert_eq!(
        erased
            .visit_table_metadata(&mut |_| ControlFlow::Break(()))
            .unwrap(),
        VisitOutcome::Stopped
    );
    assert_eq!(clock.now(), before);
    assert!(
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            writer.visit_table_metadata(&mut |_| panic!("timed visitor unwind"))
        }))
        .is_err()
    );
    assert!(matches!(
        writer.get(table, b"key"),
        Err(StoreError::TransactionLockPoisoned)
    ));
    assert!(matches!(
        writer.commit(),
        Err(CommitError::TransactionLockPoisoned)
    ));
    assert_eq!(store.read().unwrap().get(table, b"key").unwrap(), None);
}

#[test]
fn timed_emitter_failure_preserves_source_and_does_not_advance_success_time() {
    use precision_clock::Clock;
    let directory = tempfile::tempdir().unwrap();
    let store = RedbStore::open(&directory.path().join("reserve-timed.redb")).unwrap();
    let clock = Arc::new(ManualClock::new());
    let mut writer = TimedWriter {
        inner: store.write().unwrap(),
        clock: Arc::clone(&clock),
        delayed: Arc::new(AtomicBool::new(true)),
        during_payload: true,
    };
    let before = clock.now();
    let table = precision_journal::constants::CACHE_RESULTS_TABLE;
    let error = writer
        .reserve(table, b"key", 2, |fill| {
            std::io::Write::write_all(fill, b"x")?;
            Err::<std::ops::ControlFlow<()>, _>(std::io::Error::new(
                std::io::ErrorKind::UnexpectedEof,
                String::from_utf8(vec![0xff]).unwrap_err(),
            ))
        })
        .unwrap_err();
    let ReserveError::Emitter(source) = error else {
        panic!("the original timed emitter cause must survive");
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
    assert_eq!(clock.now(), before);
    assert!(matches!(
        writer.commit(),
        Err(CommitError::IncompleteReservation)
    ));
    assert_eq!(store.read().unwrap().get(table, b"key").unwrap(), None);
}
