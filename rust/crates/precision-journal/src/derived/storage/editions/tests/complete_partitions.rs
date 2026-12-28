use std::cell::Cell;
use std::ops::ControlFlow;

use precision_resource_bounds::{MemoryReservation, ResourceBounds, ScopedMemory};
use precision_store::{Store, StoreRead};

use super::super::identity::EditionIdentity;
use super::super::index_partition::{IndexPartition, verify_owned_index_partition};
use super::super::item_measures::ReservedItemMeasures;
use super::super::ownership::read_owned_production;
use super::super::resolve::ResolvedProductionFacts;
use super::super::source_census::{ReservedSourceCensus, SourcePartition, verify_source_census};
use super::item_fixture::{ItemFixture, item_fixture};
use crate::derived::tests::support::RecordingAdmission;

/// Pass memory that admits the rows, both index partitions and both censuses of the fixture.
const COMPLETE_WALK_BYTES: u64 = 16 * 1024;

/// Pass memory the verification of every row takes beside the resolved fixture production and a sibling.
fn verified_items_peak(reader: &dyn StoreRead, fixture: &ItemFixture) -> u64 {
    let admission = RecordingAdmission {
        bounds: ResourceBounds::default(),
        peak: Cell::new(0),
    };
    let memory = ScopedMemory::new(&admission);
    let _sibling = memory.reserve(32).unwrap();
    let ControlFlow::Continue(production) =
        read_owned_production(reader, &fixture.tables, fixture.source, &memory).unwrap()
    else {
        panic!("unexpected stop")
    };
    admission.peak.set(memory.retained_bytes());
    let ControlFlow::Continue(items) = production.verify_items(reader, &mut || Ok(())).unwrap()
    else {
        panic!("unexpected stop")
    };
    assert_eq!(items.unverified, None);
    admission.peak.get()
}

/// Another live reservation of the caller, grown from `spare` until a claim row lacks memory.
///
/// Only an unread claim leaves the byte total of the rows inexact.
fn pressure_on_a_claim<'memory, 'bounds>(
    reader: &dyn StoreRead,
    production: &ResolvedProductionFacts<'memory, 'bounds, RecordingAdmission>,
    memory: &'memory ScopedMemory<'bounds, RecordingAdmission>,
    spare: u64,
) -> MemoryReservation<'memory, 'bounds, RecordingAdmission> {
    const STEP_BYTES: u64 = 16;

    let mut pressure = memory.reserve(spare).unwrap();
    loop {
        pressure.grow(STEP_BYTES).unwrap();
        let ControlFlow::Continue(items) = production.verify_items(reader, &mut || Ok(())).unwrap()
        else {
            panic!("unexpected stop")
        };
        if !items.bytes_verified {
            return pressure;
        }
    }
}

/// Walks both index partitions from their owners, without a change of the retained account.
fn assert_owned_partitions(
    reader: &dyn StoreRead,
    fixture: &ItemFixture,
    memory: &ScopedMemory<'_, RecordingAdmission>,
    mut checkpoint: impl FnMut() -> Result<(), crate::JournalError>,
) {
    let retained = memory.retained_bytes();
    let mut reverse_bytes = 0;
    for partition in [IndexPartition::Owner, IndexPartition::Element] {
        let ControlFlow::Continue((count, bytes)) = verify_owned_index_partition(
            reader,
            &fixture.tables,
            partition,
            memory,
            &mut checkpoint,
        )
        .unwrap() else {
            panic!("unexpected stop")
        };
        assert_eq!(count, fixture.counts.claims);
        reverse_bytes += bytes;
        assert_eq!(memory.retained_bytes(), retained);
    }
    assert_eq!(reverse_bytes, fixture.index_bytes);
}

/// Expects only the row validation of `items` to lack pass memory, and returns that outcome.
fn assert_row_validation_held(
    items: &ReservedItemMeasures<'_, '_, RecordingAdmission>,
    fixture: &ItemFixture,
    limit: u64,
) -> crate::derived::storage::NamespaceUnverified {
    use crate::derived::storage::{UnverifiedFigure, UnverifiedOperation};

    let outcome = items
        .unverified
        .expect("the smaller shared caller allowance holds only row validation");
    assert_eq!(outcome.namespace, fixture.source.namespace);
    assert_eq!(outcome.operation, UnverifiedOperation::RowValidation);
    assert_eq!(outcome.limit, limit);
    assert!(matches!(outcome.figure, UnverifiedFigure::LowerBound(minimum) if minimum > limit));
    assert!(!items.bytes_verified);
    assert!(items.bytes <= fixture.item_bytes + fixture.index_bytes);
    outcome
}

/// Counts of the rows `partition` holds for the only source of the fixture.
fn source_census<'memory, 'bounds>(
    reader: &dyn StoreRead,
    fixture: &ItemFixture,
    partition: SourcePartition,
    memory: &'memory ScopedMemory<'bounds, RecordingAdmission>,
    checkpoint: &mut impl FnMut() -> Result<(), crate::JournalError>,
) -> ReservedSourceCensus<'memory, 'bounds, RecordingAdmission> {
    let ControlFlow::Continue(census) =
        verify_source_census(reader, &fixture.tables, partition, memory, checkpoint).unwrap()
    else {
        panic!("unexpected stop")
    };
    census
}

fn assert_source_partitions(
    reader: &dyn StoreRead,
    fixture: &ItemFixture,
    memory: &ScopedMemory<'_, RecordingAdmission>,
    checkpoint: &mut impl FnMut() -> Result<(), crate::JournalError>,
) -> u64 {
    let retained_items = memory.retained_bytes();
    let sources = source_census(
        reader,
        fixture,
        SourcePartition::Namespaces,
        memory,
        checkpoint,
    );
    assert_eq!(
        (sources.controls, sources.productions, sources.attestations),
        (1, 1, 0)
    );
    let attestations = source_census(
        reader,
        fixture,
        SourcePartition::Attestations,
        memory,
        checkpoint,
    );
    assert_eq!(
        (
            attestations.controls,
            attestations.productions,
            attestations.attestations
        ),
        (0, 0, 1)
    );
    assert_eq!(
        memory.retained_bytes(),
        retained_items + 2 * size_of::<ReservedSourceCensus<'_, '_, RecordingAdmission>>() as u64
    );
    memory.retained_bytes()
}

#[test]
fn complete_source_items_and_both_reverse_indexes_share_one_live_caller_account() {
    let fixture = item_fixture();
    for (writing, lower) in [(false, true), (true, true), (false, false), (true, false)] {
        let reader: Box<dyn StoreRead> = if writing {
            Box::new(fixture.store.write().unwrap())
        } else {
            Box::new(fixture.store.read().unwrap())
        };
        let items_peak = verified_items_peak(&*reader, &fixture);
        let limit = COMPLETE_WALK_BYTES;
        let admission = RecordingAdmission {
            bounds: ResourceBounds::builder().pass_memory_bytes(limit).build(),
            peak: Cell::new(0),
        };
        let memory = ScopedMemory::new(&admission);
        let sibling = memory.reserve(32).unwrap();
        let ControlFlow::Continue(production) =
            read_owned_production(&*reader, &fixture.tables, fixture.source, &memory).unwrap()
        else {
            panic!("unexpected stop")
        };
        assert_eq!(production.location, fixture.source);
        let retained_production = memory.retained_bytes();
        // This fixture has only an observed edition. The absent confirmation has no digest to retain.
        assert_eq!(
            retained_production,
            32 + (size_of_val(&production) - size_of::<EditionIdentity>()) as u64,
            "the sibling and the production with one active edition"
        );
        let pressure =
            lower.then(|| pressure_on_a_claim(&*reader, &production, &memory, limit - items_peak));
        let mut checkpoints = 0;
        let mut checkpoint = || {
            checkpoints += 1;
            Ok(())
        };
        let ControlFlow::Continue(items) =
            production.verify_items(&*reader, &mut checkpoint).unwrap()
        else {
            panic!("unexpected stop")
        };
        assert_eq!(items.counts, fixture.counts);
        assert_eq!(items.digest, fixture.digest);
        if lower {
            let outcome = assert_row_validation_held(&items, &fixture, limit);
            eprintln!("complete_caller_scoped_outcome={outcome:?} writer={writing}");
            drop(items);
            drop(production);
            drop(pressure);
            assert_eq!(memory.retained_bytes(), 32);
            drop(sibling);
            assert_eq!(memory.retained_bytes(), 0);
            continue;
        }
        assert_eq!(items.bytes, fixture.item_bytes + fixture.index_bytes);
        assert_eq!(items.memory, fixture.memory);
        assert_eq!(items.unverified, None);
        assert!(items.bytes_verified);
        let retained_items = retained_production
            + size_of::<ReservedItemMeasures<'_, '_, RecordingAdmission>>() as u64;
        assert_eq!(memory.retained_bytes(), retained_items);
        assert_owned_partitions(&*reader, &fixture, &memory, &mut checkpoint);
        let retained = assert_source_partitions(&*reader, &fixture, &memory, &mut checkpoint);
        assert!(checkpoints > 0);
        eprintln!(
            "complete_source_item_index_caller_workspace={} writer={writing} retained={retained}",
            admission.peak.get()
        );
        assert_eq!(memory.retained_bytes(), retained_items);
        drop(items);
        assert_eq!(memory.retained_bytes(), retained_production);
        drop(production);
        assert_eq!(memory.retained_bytes(), 32);
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
    }
}
