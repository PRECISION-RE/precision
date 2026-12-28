//! A publication rewrites the rows that change and no others: an unchanged namespace writes no row.

use std::cell::RefCell;
use std::ops::{Bound, ControlFlow};
use std::rc::Rc;

use precision_journal::{Journal, PendingCause, PublicationResources};
use precision_resource_bounds::ResourceBounds;
use precision_store::CommitError;
use precision_store::{
    KeyValue, ReserveError, ReservedFill, Store, StoreRead, StoreWriter, TableName, VisitOutcome,
};
use precision_store_redb::{RedbReader, RedbStore, RedbWriter};

use crate::common::Project;
use crate::common::native_publication::native_fixture;

type Puts = Rc<RefCell<crate::common::RecordedRows>>;

/// Whether this test thread wrote through a recording writer, and whether a scan followed the first write.
#[derive(Clone, Copy, Default)]
struct WritePhase {
    wrote: bool,
    scanned_after_write: bool,
}

thread_local! {
    static WRITE_PHASE: RefCell<WritePhase> = RefCell::new(WritePhase::default());
}

fn note_write() {
    WRITE_PHASE.with_borrow_mut(|phase| phase.wrote = true);
}

fn note_scan() {
    WRITE_PHASE.with_borrow_mut(|phase| {
        if phase.wrote {
            phase.scanned_after_write = true;
        }
    });
}

fn reset_write_phase() {
    WRITE_PHASE.with_borrow_mut(|phase| *phase = WritePhase::default());
}

fn write_phase() -> WritePhase {
    WRITE_PHASE.with_borrow(|phase| *phase)
}

/// A store that records every row put through its writers.
struct RecordingStore {
    inner: RedbStore,
    puts: Puts,
    publication_delay: Option<(
        std::sync::Arc<precision_clock::ManualClock>,
        std::sync::Arc<std::sync::atomic::AtomicBool>,
        std::time::Duration,
    )>,
}

struct RecordingWriter {
    inner: RedbWriter,
    puts: Puts,
    publication_delay: Option<(
        std::sync::Arc<precision_clock::ManualClock>,
        std::sync::Arc<std::sync::atomic::AtomicBool>,
        std::time::Duration,
    )>,
}

impl Store for RecordingStore {
    type Reader = RedbReader;
    type Writer = RecordingWriter;

    fn open(path: &std::path::Path) -> Result<Self, precision_store::OpenError> {
        Ok(Self {
            inner: RedbStore::open(path)?,
            puts: Rc::new(RefCell::new(crate::common::RecordedRows::default())),
            publication_delay: None,
        })
    }

    fn read(&self) -> Result<Self::Reader, precision_store::StoreError> {
        self.inner.read()
    }

    fn write(&self) -> Result<Self::Writer, precision_store::StoreError> {
        Ok(RecordingWriter {
            inner: self.inner.write()?,
            puts: self.puts.clone(),
            publication_delay: self.publication_delay.clone(),
        })
    }
}

impl StoreRead for RecordingWriter {
    fn visit(
        &self,
        table: TableName<'_>,
        key: &[u8],
        visitor: &mut precision_store::EntryVisitor<'_>,
    ) -> Result<VisitOutcome, precision_store::StoreError> {
        self.inner.visit(table, key, visitor)
    }

    fn visit_range(
        &self,
        table: TableName<'_>,
        start: Bound<&[u8]>,
        end: Bound<&[u8]>,
        visitor: &mut precision_store::EntryVisitor<'_>,
    ) -> Result<VisitOutcome, precision_store::StoreError> {
        note_scan();
        self.inner.visit_range(table, start, end, visitor)
    }

    fn visit_last(
        &self,
        table: TableName<'_>,
        visitor: &mut precision_store::EntryVisitor<'_>,
    ) -> Result<VisitOutcome, precision_store::StoreError> {
        self.inner.visit_last(table, visitor)
    }

    fn get(
        &self,
        table: TableName<'_>,
        key: &[u8],
    ) -> Result<Option<Vec<u8>>, precision_store::StoreError> {
        self.inner.get(table, key)
    }

    fn scan_from(
        &self,
        table: TableName<'_>,
        start: &[u8],
        limit: usize,
    ) -> Result<Vec<KeyValue>, precision_store::StoreError> {
        note_scan();
        self.inner.scan_from(table, start, limit)
    }

    fn scan_range(
        &self,
        table: TableName<'_>,
        start: &[u8],
        end: &[u8],
        limit: usize,
    ) -> Result<Vec<KeyValue>, precision_store::StoreError> {
        note_scan();
        self.inner.scan_range(table, start, end, limit)
    }

    fn last(&self, table: TableName<'_>) -> Result<Option<KeyValue>, precision_store::StoreError> {
        self.inner.last(table)
    }

    fn visit_table_metadata(
        &self,
        visitor: &mut precision_store::TableMetadataVisitor<'_>,
    ) -> Result<VisitOutcome, precision_store::StoreError> {
        note_scan();
        self.inner.visit_table_metadata(visitor)
    }
    fn inspect_table(
        &self,
        table: TableName<'_>,
    ) -> Result<precision_store::TableInspection, precision_store::StoreError> {
        self.inner.inspect_table(table)
    }
}

impl RecordingWriter {
    fn note_catalogue_root_write(&self, table: TableName<'_>, key: &[u8]) {
        if table == precision_journal::constants::DERIVED_CATALOG_TABLE
            && key == b"current"
            && let Some((clock, enabled, duration)) = &self.publication_delay
            && enabled.load(std::sync::atomic::Ordering::SeqCst)
        {
            clock.advance(*duration);
        }
    }
}

impl StoreWriter for RecordingWriter {
    fn put(
        &mut self,
        table: TableName<'_>,
        key: &[u8],
        value: &[u8],
    ) -> Result<(), precision_store::StoreError> {
        self.puts.borrow_mut().record(table, key)?;
        note_write();
        self.inner.put(table, key, value)?;
        self.note_catalogue_root_write(table, key);
        Ok(())
    }

    fn delete(
        &mut self,
        table: TableName<'_>,
        key: &[u8],
    ) -> Result<(), precision_store::StoreError> {
        note_write();
        self.inner.delete(table, key)
    }

    fn drop_table(&mut self, table: TableName<'_>) -> Result<(), precision_store::StoreError> {
        note_write();
        self.inner.drop_table(table)
    }

    fn reserve<E: std::error::Error + 'static>(
        &mut self,
        table: TableName<'_>,
        key: &[u8],
        length: usize,
        emit: impl FnOnce(&mut ReservedFill<'_>) -> Result<std::ops::ControlFlow<()>, E>,
    ) -> Result<std::ops::ControlFlow<()>, ReserveError<E>> {
        self.puts.borrow_mut().record(table, key)?;
        note_write();
        let outcome = self.inner.reserve(table, key, length, emit)?;
        if outcome.is_continue() {
            self.note_catalogue_root_write(table, key);
        }
        Ok(outcome)
    }

    fn commit(self) -> Result<(), CommitError> {
        self.inner.commit()
    }
}

#[test]
fn a_guarded_range_keeps_the_recording_write_phase_assertion() {
    reset_write_phase();
    let directory = tempfile::tempdir().unwrap();
    let store = RecordingStore::open(&directory.path().join("recording.redb")).unwrap();
    let mut writer = store.write().unwrap();
    let table = TableName::new("guarded-recording").unwrap();
    writer.put(table, b"a", b"payload").unwrap();
    writer
        .visit_range(table, Bound::Unbounded, Bound::Unbounded, &mut |_, _| {
            ControlFlow::Break(())
        })
        .unwrap();
    assert!(write_phase().scanned_after_write);
    reset_write_phase();
}

/// Publishes a zero-claim native namespace through the journal and returns its namespace digest.
fn publish(journal: &Journal<RecordingStore>, code: &[u8]) -> Vec<u8> {
    let fixture = native_fixture(code);
    let namespace = fixture.recipe.namespace().unwrap();
    let snapshot = journal
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot completed");
    let capability = journal
        .register_native_producer(fixture.recipe.clone())
        .unwrap();
    journal
        .publish_namespace_fixture(
            &capability,
            snapshot.revision(),
            fixture.claims.clone(),
            fixture.certificate(&snapshot, &[]).unwrap(),
            fixture.qualification.clone(),
            &PublicationResources::builder()
                .producer(&fixture.run)
                .build(),
        )
        .unwrap()
        .continue_value()
        .expect("publication completed");
    namespace.identity().digest().to_vec()
}

#[test]
fn a_publication_writes_no_row_of_an_unchanged_namespace() {
    let project = Project::new();
    let Project { directory, journal } = project;
    drop(journal);
    let puts: Puts = Rc::new(RefCell::new(crate::common::RecordedRows::default()));
    let store = RecordingStore::open(&Project::store_path(&directory)).unwrap();
    let store = RecordingStore {
        inner: store.inner,
        puts: puts.clone(),
        publication_delay: None,
    };
    let journal = crate::common::open_journal(store, directory.path(), ResourceBounds::default())
        .unwrap()
        .continue_value()
        .expect("journal open completed");
    let unchanged = publish(&journal, &[0xc3]);
    puts.borrow_mut().clear();
    let added = publish(&journal, &[0x90, 0xc3]);
    assert_ne!(unchanged, added);
    let writes = puts.borrow();
    assert!(
        !writes
            .iter()
            .any(|(table, key)| table.as_str() == "derived-namespaces-g1" && *key == unchanged),
        "the unchanged namespace header was rewritten"
    );
    assert!(
        writes
            .iter()
            .any(|(table, key)| table.as_str() == "derived-namespaces-g1" && *key == added),
        "the added namespace header was not written"
    );
}

#[test]
fn an_upstream_witness_is_stable_while_its_namespace_is_unchanged() {
    use precision_claims::ReadSelector;
    let project = Project::new();
    let Project { directory, journal } = project;
    drop(journal);
    let puts: Puts = Rc::new(RefCell::new(crate::common::RecordedRows::default()));
    let store = RecordingStore::open(&Project::store_path(&directory)).unwrap();
    let store = RecordingStore {
        inner: store.inner,
        puts,
        publication_delay: None,
    };
    let journal = crate::common::open_journal(store, directory.path(), ResourceBounds::default())
        .unwrap()
        .continue_value()
        .expect("journal open completed");
    publish(&journal, &[0xc3]);
    let namespace = native_fixture(&[0xc3]).recipe.namespace().unwrap();
    let fixture = native_fixture(&[0xc3]);
    let witness = |journal: &Journal<RecordingStore>| {
        fixture
            .certificate(
                &journal
                    .arbitration_snapshot()
                    .unwrap()
                    .continue_value()
                    .expect("snapshot completed"),
                &[ReadSelector::Upstream { namespace }],
            )
            .unwrap()
            .observations()
            .to_vec()
    };
    let before = witness(&journal);
    publish(&journal, &[0x90, 0xc3]);
    assert_eq!(witness(&journal), before);
}

#[test]
fn a_state_change_writes_the_namespace_header_and_the_root_only() {
    let project = Project::new();
    let Project { directory, journal } = project;
    drop(journal);
    let puts: Puts = Rc::new(RefCell::new(crate::common::RecordedRows::default()));
    let store = RecordingStore::open(&Project::store_path(&directory)).unwrap();
    let store = RecordingStore {
        inner: store.inner,
        puts: puts.clone(),
        publication_delay: None,
    };
    let journal = crate::common::open_journal(store, directory.path(), ResourceBounds::default())
        .unwrap()
        .continue_value()
        .expect("journal open completed");
    let namespace = publish(&journal, &[0xc3]);
    let capability = journal
        .register_native_producer(native_fixture(&[0xc3]).recipe)
        .unwrap();
    let revision = journal
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot completed")
        .revision();
    puts.borrow_mut().clear();
    journal
        .producer_pending(&capability, revision, PendingCause::Invoking)
        .unwrap()
        .continue_value()
        .expect("pending publication completed");
    let writes = puts.borrow();
    assert!(
        writes.iter().all(|(table, _)| {
            table.as_str() == "derived-namespaces-g1" || table.as_str() == "derived-catalog-g1"
        }),
        "a state change wrote rows outside its header and the root: {writes:?}"
    );
    assert!(
        writes
            .iter()
            .any(|(table, key)| table.as_str() == "derived-namespaces-g1" && *key == namespace),
        "the changed namespace header was not written"
    );
}

#[test]
fn a_state_change_scans_no_row_after_its_first_write() {
    let project = Project::new();
    let Project { directory, journal } = project;
    drop(journal);
    let store = RecordingStore::open(&Project::store_path(&directory)).unwrap();
    let journal = crate::common::open_journal(store, directory.path(), ResourceBounds::default())
        .unwrap()
        .continue_value()
        .expect("journal open completed");
    publish(&journal, &[0xc3]);
    let capability = journal
        .register_native_producer(native_fixture(&[0xc3]).recipe)
        .unwrap();
    let revision = journal
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot completed")
        .revision();
    reset_write_phase();
    journal
        .producer_pending(&capability, revision, PendingCause::Invoking)
        .unwrap()
        .continue_value()
        .expect("pending publication completed");
    let phase = write_phase();
    assert!(phase.wrote, "the state change wrote no row");
    assert!(
        !phase.scanned_after_write,
        "the publication scanned the store after writing its first row"
    );
}

#[test]
fn recording_admission_refuses_before_write_and_preserves_the_resource_source() {
    reset_write_phase();
    let directory = tempfile::tempdir().unwrap();
    let store = RecordingStore::open(&directory.path().join("refused-recording.redb")).unwrap();
    *store.puts.borrow_mut() = crate::common::RecordedRows::with_bounds(
        ResourceBounds::builder().pass_memory_bytes(0).build(),
    );
    let mut writer = store.write().unwrap();
    let error = writer
        .put(
            precision_store::table_name!("record-refusal"),
            b"key",
            b"value",
        )
        .unwrap_err();
    let precision_store::StoreError::Backend(source) = error else {
        panic!("typed source required")
    };
    assert!(
        std::error::Error::source(&source)
            .unwrap()
            .is::<precision_resource_bounds::ResourceBoundError>()
    );
    assert!(!write_phase().wrote);
    assert_eq!(store.puts.borrow().len(), 0);
    writer.commit().unwrap();
    assert_eq!(
        store
            .read()
            .unwrap()
            .get(precision_store::table_name!("record-refusal"), b"key")
            .unwrap(),
        None
    );
}

#[test]
fn recording_metadata_and_unwind_keep_transaction_refusal() {
    let directory = tempfile::tempdir().unwrap();
    let store = RecordingStore::open(&directory.path().join("unwind-recording.redb")).unwrap();
    let mut writer = store.write().unwrap();
    let dynamic = String::from("recorded-dynamic");
    let table = TableName::new(&dynamic).unwrap();
    writer.put(table, b"key", b"value").unwrap();
    assert_eq!(store.puts.borrow()[0].0, dynamic);
    assert!(
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            writer.visit_table_metadata(&mut |_| panic!("recorded visitor unwind"))
        }))
        .is_err()
    );
    assert!(matches!(
        writer.get(table, b"key"),
        Err(precision_store::StoreError::TransactionLockPoisoned)
    ));
    assert!(matches!(
        writer.commit(),
        Err(CommitError::TransactionLockPoisoned)
    ));
    assert_eq!(store.read().unwrap().get(table, b"key").unwrap(), None);
}

fn clocked_publication_journal(
    bounds: ResourceBounds,
    clock: &std::sync::Arc<precision_clock::ManualClock>,
    enabled: &std::sync::Arc<std::sync::atomic::AtomicBool>,
    delay: std::time::Duration,
) -> (tempfile::TempDir, Journal<RecordingStore>) {
    let Project { directory, journal } = Project::new();
    drop(journal);
    let mut store = RecordingStore::open(&Project::store_path(&directory)).unwrap();
    store.publication_delay = Some((
        std::sync::Arc::clone(clock),
        std::sync::Arc::clone(enabled),
        delay,
    ));
    let memory = precision_resource_bounds::ScopedMemory::new(&bounds);
    let journal = Journal::open_with_clock(
        store,
        directory.path(),
        bounds,
        std::sync::Arc::clone(clock) as std::sync::Arc<dyn precision_clock::Clock>,
        &memory,
        &|| Ok(()),
    )
    .unwrap()
    .continue_value()
    .expect("journal open completed");
    (directory, journal)
}

#[test]
fn publication_transaction_uses_its_journal_clock_with_and_without_a_bound_context() {
    use precision_resource_bounds::{ResourceBound, ResourceBoundError, ResourceRunOwner};
    use std::sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    };
    for bind_context in [false, true] {
        let clock = Arc::new(precision_clock::ManualClock::new());
        let enabled = Arc::new(AtomicBool::new(false));
        let (_directory, journal) = clocked_publication_journal(
            ResourceBounds::builder().pass_time_budget_ms(3).build(),
            &clock,
            &enabled,
            std::time::Duration::from_millis(1000),
        );
        let fixture = native_fixture(&[0xc3]);
        let declarations = fixture.run.resources().declarations();
        let owner_bounds = ResourceBounds::default();
        let parent = ResourceRunOwner::builder()
            .bounds(&owner_bounds)
            .declarations(&declarations)
            .build();
        let context = precision_pass_host::PassContext::builder()
            .resources(parent.resources())
            .deadline(precision_clock::Deadline::starting_with(
                Arc::clone(&clock) as Arc<dyn precision_clock::Clock>,
                owner_bounds.pass_time_budget(),
            ))
            .build();
        let (owner, producer_context) = context
            .producer_scope(&owner_bounds, &declarations)
            .unwrap();
        context.checkpoint().unwrap();
        let snapshot = journal
            .arbitration_snapshot()
            .unwrap()
            .continue_value()
            .expect("snapshot completed");
        let before = snapshot.revision();
        let std::ops::ControlFlow::Continue(reads) =
            snapshot.read_certificate(&[], &producer_context).unwrap()
        else {
            panic!("unexpected projection stop");
        };
        let capability = journal.register_native_producer(fixture.recipe).unwrap();
        enabled.store(true, Ordering::SeqCst);
        let error = journal
            .publish_namespace_fixture(
                &capability,
                before,
                fixture.claims,
                reads,
                fixture.qualification,
                &PublicationResources::builder()
                    .producer(&owner)
                    .maybe_enclosing_context(bind_context.then_some(&context))
                    .build(),
            )
            .unwrap_err();
        assert!(
            matches!(
                error,
                precision_journal::JournalError::Derived(precision_journal::DerivedError::Bound(
                    ResourceBoundError::LimitReached {
                        bound: ResourceBound::PassTimeBudget,
                        limit: 3,
                        attempted: 1000,
                    }
                ))
            ),
            "the independent publication duration must use the injected clock: {error:?}"
        );
        owner.validate_publication().unwrap();
        enabled.store(false, Ordering::SeqCst);
        assert_eq!(
            journal
                .arbitration_snapshot()
                .unwrap()
                .continue_value()
                .expect("snapshot completed")
                .revision(),
            before
        );
    }
}

#[test]
fn publication_preserves_original_deadline_expiry_and_the_first_numeric_refusal() {
    use precision_resource_bounds::{ResourceBound, ResourceBoundError, ResourceRunOwner};
    use std::sync::{Arc, atomic::AtomicBool};
    for prior_refusal in [false, true] {
        let clock = Arc::new(precision_clock::ManualClock::new());
        let enabled = Arc::new(AtomicBool::new(false));
        let (_directory, journal) = clocked_publication_journal(
            ResourceBounds::default(),
            &clock,
            &enabled,
            std::time::Duration::ZERO,
        );
        let fixture = native_fixture(&[0xc3]);
        let declarations = fixture.run.resources().declarations();
        let owner_bounds = ResourceBounds::builder()
            .pass_time_budget_ms(3)
            .pass_memory_bytes(0)
            .build();
        let owner = ResourceRunOwner::builder()
            .bounds(&owner_bounds)
            .declarations(&declarations)
            .build();
        let context = precision_pass_host::PassContext::builder()
            .resources(owner.resources())
            .deadline(precision_clock::Deadline::starting_with(
                Arc::clone(&clock) as Arc<dyn precision_clock::Clock>,
                owner_bounds.pass_time_budget(),
            ))
            .build();
        context.checkpoint().unwrap();
        if prior_refusal {
            assert!(
                owner
                    .resources()
                    .check(ResourceBound::PassMemory, 1)
                    .is_err()
            );
        }
        let snapshot = journal
            .arbitration_snapshot()
            .unwrap()
            .continue_value()
            .expect("snapshot completed");
        let before = snapshot.revision();
        let reads = fixture.certificate(&snapshot, &[]).unwrap();
        let capability = journal.register_native_producer(fixture.recipe).unwrap();
        clock.advance(std::time::Duration::from_millis(4));
        let error = journal
            .publish_namespace_fixture(
                &capability,
                before,
                fixture.claims,
                reads,
                fixture.qualification,
                &PublicationResources::builder().producer(&owner).build(),
            )
            .unwrap_err();
        match (prior_refusal, error) {
            (
                false,
                precision_journal::JournalError::Derived(precision_journal::DerivedError::Graph(
                    precision_pass_host::PassStop::DeadlineReached,
                )),
            )
            | (
                true,
                precision_journal::JournalError::Derived(precision_journal::DerivedError::Bound(
                    ResourceBoundError::LimitReached {
                        bound: ResourceBound::PassMemory,
                        limit: 0,
                        attempted: 1,
                    },
                )),
            ) => {}
            (_, other) => panic!("the original first cause must survive publication: {other:?}"),
        }
        assert_eq!(
            journal
                .arbitration_snapshot()
                .unwrap()
                .continue_value()
                .expect("snapshot completed")
                .revision(),
            before
        );
    }
}

#[test]
fn recording_name_admission_reaches_the_name_charge_before_writing() {
    crate::common::assert_name_charge_boundary(|bounds, name, key| {
        reset_write_phase();
        let directory = tempfile::tempdir().unwrap();
        let store = RecordingStore::open(&directory.path().join("name-recording.redb")).unwrap();
        let observed = Rc::clone(&store.puts);
        *observed.borrow_mut() = crate::common::RecordedRows::with_bounds(bounds);
        let result = store
            .write()
            .unwrap()
            .put(TableName::new(name).unwrap(), key, b"value");
        assert_eq!(write_phase().wrote, result.is_ok());
        drop(store);
        let rows = Rc::try_unwrap(observed).unwrap().into_inner();
        (result, rows)
    });
}

#[test]
fn recording_partial_reserve_preserves_cause_and_irreversible_rollback() {
    let directory = tempfile::tempdir().unwrap();
    let store = RecordingStore::open(&directory.path().join("reserve-recording.redb")).unwrap();
    let table = precision_store::table_name!("recorded-reserve");
    let mut seed = store.write().unwrap();
    seed.put(table, b"key", b"original").unwrap();
    seed.commit().unwrap();
    let mut writer = store.write().unwrap();
    let failure = writer
        .reserve(table, b"key", 2, |fill| {
            std::io::Write::write_all(fill, b"x")?;
            Err::<std::ops::ControlFlow<()>, _>(std::io::Error::new(
                std::io::ErrorKind::UnexpectedEof,
                String::from_utf8(vec![0xff]).unwrap_err(),
            ))
        })
        .unwrap_err();
    let ReserveError::Emitter(source) = failure else {
        panic!("the original recording emitter cause must survive");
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
    writer
        .reserve(table, b"later", 2, |fill| {
            std::io::Write::write_all(fill, b"ok").map(std::ops::ControlFlow::Continue)
        })
        .unwrap()
        .continue_value()
        .expect("reservation completed");
    assert!(matches!(
        writer.commit(),
        Err(CommitError::IncompleteReservation)
    ));
    let reader = store.read().unwrap();
    assert_eq!(
        reader.get(table, b"key").unwrap(),
        Some(b"original".to_vec())
    );
    assert_eq!(reader.get(table, b"later").unwrap(), None);
    let mut fresh = store.write().unwrap();
    fresh.put(table, b"fresh", b"healthy").unwrap();
    fresh.commit().unwrap();
    assert_eq!(
        store.read().unwrap().get(table, b"fresh").unwrap(),
        Some(b"healthy".to_vec())
    );
    assert_eq!(
        reader.get(table, b"key").unwrap(),
        Some(b"original".to_vec())
    );
}
