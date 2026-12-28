use std::cell::Cell;
use std::panic::{AssertUnwindSafe, catch_unwind};

use precision_binary_model::InputIdentity;
use precision_claims::NamespaceId;
use precision_project_format::encode_record;
use precision_resource_bounds::ResourceBounds;
use precision_resource_bounds::ScopedMemory;
use precision_store::{CommitError, ReserveError, Store, StoreRead, StoreWriter};
use precision_store_redb::RedbStore;

use super::super::super::identity::EditionIdentity;
use super::super::super::location::EditionLocation;
use super::super::ImmutableStageError;
use super::super::production::stage_production;
use super::super::record_id::ImmutableRecordId;
use crate::JournalError;
use crate::derived::FamilyTables;
use crate::schema::FamilyGeneration;

mod probe;
mod reservation_producer;
use probe::Probe;
use reservation_producer::ReservationProducer;

fn open() -> (tempfile::TempDir, RedbStore, FamilyTables, EditionLocation) {
    let directory = tempfile::tempdir().unwrap();
    let store = RedbStore::open(&directory.path().join("immutable-record.redb")).unwrap();
    let location = EditionLocation {
        namespace: NamespaceId::new(InputIdentity::of_content(b"record namespace")),
        edition: EditionIdentity::new(InputIdentity::of_content(b"record production")),
    };
    (
        directory,
        store,
        FamilyTables::of(FamilyGeneration::FIRST),
        location,
    )
}

fn stored(store: &RedbStore, tables: &FamilyTables, location: EditionLocation) -> Option<Vec<u8>> {
    store
        .read()
        .unwrap()
        .get(tables.namespaces().unwrap(), &location.key())
        .unwrap()
}

#[test]
fn insertion_keeps_exact_canonical_bytes_and_the_original_receipt_grant_through_commit() {
    let (_directory, store, tables, location) = open();
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let sibling = memory.reserve(32).unwrap();
    let probe = Probe { value: 7 };
    let expected = encode_record(&probe).unwrap();
    let mut writer = store.write().unwrap();
    let receipt = stage_production(&mut writer, &tables, location, &probe, &memory, &mut || {
        Ok(())
    })
    .unwrap()
    .continue_value()
    .expect("production staging completed");
    assert_eq!(receipt.inserted_length, Some(expected.len() as u64));
    assert_eq!(
        receipt.row_diff(location.key().len()).unwrap().added,
        (location.key().len() + expected.len()) as u64
    );
    assert!(memory.retained_bytes() > 32);
    writer.commit().unwrap();
    assert_eq!(stored(&store, &tables, location), Some(expected));
    assert!(memory.retained_bytes() > 32);
    drop(receipt);
    assert_eq!(memory.retained_bytes(), 32);
    drop(sibling);
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn a_repeat_is_a_noop_and_a_changed_record_cannot_replace_committed_immutable_bytes() {
    let (_directory, store, tables, location) = open();
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let original = Probe { value: 7 };
    let mut writer = store.write().unwrap();
    drop(
        stage_production(
            &mut writer,
            &tables,
            location,
            &original,
            &memory,
            &mut || Ok(()),
        )
        .unwrap()
        .continue_value()
        .expect("production staging completed"),
    );
    writer.commit().unwrap();
    let mut writer = store.write().unwrap();
    let receipt = stage_production(
        &mut writer,
        &tables,
        location,
        &original,
        &memory,
        &mut || Ok(()),
    )
    .unwrap()
    .continue_value()
    .expect("production staging completed");
    assert_eq!(receipt.inserted_length, None);
    assert_eq!(
        receipt.row_diff(location.key().len()).unwrap(),
        crate::derived::accounting::RowDiff::default()
    );
    drop(receipt);
    let failure = stage_production(
        &mut writer,
        &tables,
        location,
        &Probe { value: 8 },
        &memory,
        &mut || Ok(()),
    )
    .unwrap_err();
    assert!(
        matches!(failure, ImmutableStageError::Conflict { location: actual, generation,
        record: ImmutableRecordId::Production } if *actual == location && generation == tables.generation())
    );
    writer.commit().unwrap();
    assert_eq!(
        stored(&store, &tables, location),
        Some(encode_record(&original).unwrap())
    );
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn a_conflict_after_an_insertion_rolls_back_when_the_owning_transaction_is_abandoned() {
    let (_directory, store, tables, location) = open();
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let mut writer = store.write().unwrap();
    drop(
        stage_production(
            &mut writer,
            &tables,
            location,
            &Probe { value: 1 },
            &memory,
            &mut || Ok(()),
        )
        .unwrap()
        .continue_value()
        .expect("production staging completed"),
    );
    let failure = stage_production(
        &mut writer,
        &tables,
        location,
        &Probe { value: 2 },
        &memory,
        &mut || Ok(()),
    )
    .unwrap_err();
    assert!(
        matches!(failure, ImmutableStageError::Conflict { location: actual, .. } if *actual == location)
    );
    drop(writer);
    assert_eq!(stored(&store, &tables, location), None);
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn growing_and_shrinking_fills_poison_the_writer_and_preserve_the_original_store() {
    for producer in [
        ReservationProducer::Growing(Cell::new(0)),
        ReservationProducer::Shrinking(Cell::new(0)),
    ] {
        let (_directory, store, tables, location) = open();
        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let sibling = memory.reserve(32).unwrap();
        let mut writer = store.write().unwrap();
        let failure = stage_production(
            &mut writer,
            &tables,
            location,
            &producer,
            &memory,
            &mut || Ok(()),
        )
        .unwrap_err();
        assert!(
            matches!(
                failure,
                ImmutableStageError::Source(JournalError::Reservation(ReserveError::Fill(_)))
            ),
            "{failure:?}"
        );
        assert_eq!(memory.retained_bytes(), 32);
        assert!(matches!(
            writer.commit(),
            Err(CommitError::IncompleteReservation)
        ));
        assert_eq!(stored(&store, &tables, location), None);
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
    }
}

#[test]
fn cancelling_a_fill_preserves_the_original_emission_error_and_poisons_the_writer() {
    let (_directory, store, tables, location) = open();
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let mut writer = store.write().unwrap();
    let producer = ReservationProducer::Cancelling(Cell::new(0));
    let failure = stage_production(
        &mut writer,
        &tables,
        location,
        &producer,
        &memory,
        &mut || Ok(()),
    )
    .unwrap_err();
    assert!(
        matches!(
            failure,
            ImmutableStageError::Source(JournalError::Emission(_))
        ),
        "{failure:?}"
    );
    assert_eq!(memory.retained_bytes(), 0);
    assert!(matches!(
        writer.commit(),
        Err(CommitError::IncompleteReservation)
    ));
    assert_eq!(stored(&store, &tables, location), None);
}

#[test]
fn a_stop_after_the_last_filled_byte_keeps_the_writer_uncommittable() {
    use precision_wire_model::{NodeVisitor, TypedFailureCapture, WireNode, WireValue};
    use std::ops::ControlFlow;

    #[derive(Debug)]
    struct StopAfterFill<'a> {
        calls: Cell<usize>,
        capture: &'a TypedFailureCapture,
    }
    impl WireValue for StopAfterFill<'_> {
        fn visit_root(&self, visitor: &mut NodeVisitor<'_>) -> ControlFlow<()> {
            let calls = self.calls.get() + 1;
            self.calls.set(calls);
            let outcome = visitor(WireNode::Boolean(true));
            if calls == 2 {
                assert!(outcome.is_continue());
                assert_eq!(self.capture.capture(), Ok(true));
            }
            outcome
        }
    }

    let (_directory, store, tables, location) = open();
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let mut writer = store.write().unwrap();
    let stopped = precision_wire_model::with_typed_failure_scope(|capture| {
        let producer = StopAfterFill {
            calls: Cell::new(0),
            capture,
        };
        let outcome = stage_production(
            &mut writer,
            &tables,
            location,
            &producer,
            &memory,
            &mut || Ok(()),
        )
        .unwrap();
        assert!(outcome.is_break());
        assert_eq!(producer.calls.get(), 2);
        Err::<(), _>(std::io::Error::from(std::io::ErrorKind::Interrupted))
    });
    assert!(
        matches!(stopped, Err(precision_wire_model::TypedFailureBoundaryError::Operation(source)) if source.kind() == std::io::ErrorKind::Interrupted)
    );
    assert!(matches!(
        writer.commit(),
        Err(CommitError::IncompleteReservation)
    ));
    assert_eq!(stored(&store, &tables, location), None);
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn a_producer_completion_fault_after_the_last_byte_cannot_commit() {
    let (_directory, store, tables, location) = open();
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let mut writer = store.write().unwrap();
    let producer = ReservationProducer::LateStop(Cell::new(0));
    let failure = stage_production(
        &mut writer,
        &tables,
        location,
        &producer,
        &memory,
        &mut || Ok(()),
    )
    .unwrap_err();
    assert!(matches!(
        failure,
        ImmutableStageError::Source(JournalError::Emission(_))
    ));
    assert!(matches!(
        writer.commit(),
        Err(CommitError::IncompleteReservation)
    ));
    assert_eq!(stored(&store, &tables, location), None);
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn an_unwinding_fill_leaves_no_committable_writer_and_releases_the_original_account() {
    let (_directory, store, tables, location) = open();
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let sibling = memory.reserve(32).unwrap();
    let mut writer = store.write().unwrap();
    let producer = ReservationProducer::Panicking(Cell::new(0));
    let unwound = catch_unwind(AssertUnwindSafe(|| {
        stage_production(
            &mut writer,
            &tables,
            location,
            &producer,
            &memory,
            &mut || Ok(()),
        )
    }));
    assert!(unwound.is_err());
    assert_eq!(memory.retained_bytes(), 32);
    assert!(matches!(
        writer.commit(),
        Err(CommitError::TransactionLockPoisoned)
    ));
    assert_eq!(stored(&store, &tables, location), None);
    drop(sibling);
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn a_count_refusal_never_reserves_store_bytes_or_poisons_the_writer() {
    let (_directory, store, tables, location) = open();
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let mut writer = store.write().unwrap();
    let failure = stage_production(
        &mut writer,
        &tables,
        location,
        &Probe { value: u64::MAX },
        &memory,
        &mut || Ok(()),
    )
    .unwrap_err();
    assert!(
        matches!(
            failure,
            ImmutableStageError::Source(JournalError::Emission(_))
        ),
        "{failure:?}"
    );
    assert_eq!(memory.retained_bytes(), 0);
    writer.commit().unwrap();
    assert_eq!(stored(&store, &tables, location), None);
}
