use std::cell::Cell;

use precision_binary_model::InputIdentity;
use precision_resource_bounds::{ResourceBound, ResourceBoundError, ResourceBounds};
use precision_store::{Store, StoreRead, StoreWriter};

use super::*;
use crate::derived::storage::editions::error::SourceResolutionError;
use crate::derived::storage::editions::ownership::ProductionOwnershipError;
use crate::derived::storage::editions::tests::item_fixture::item_fixture;
use crate::derived::tests::support::RecordingAdmission;

#[test]
fn every_physical_source_is_checked_with_exact_counts_bytes_and_only_live_result_residency() {
    let fixture = item_fixture();
    for writing in [false, true] {
        let reader: Box<dyn StoreRead> = if writing {
            Box::new(fixture.store.write().unwrap())
        } else {
            Box::new(fixture.store.read().unwrap())
        };
        let (namespace_bytes, attestation_bytes) = source_byte_counts(&*reader, &fixture);
        let admission = RecordingAdmission {
            bounds: ResourceBounds::builder().pass_memory_bytes(16_384).build(),
            peak: Cell::new(0),
        };
        let memory = ScopedMemory::new(&admission);
        let sibling = memory.reserve(32).unwrap();
        let mut checkpoints = 0;
        let ControlFlow::Continue(namespaces) = verify_source_census(
            &*reader,
            &fixture.tables,
            SourcePartition::Namespaces,
            &memory,
            || {
                checkpoints += 1;
                Ok(())
            },
        )
        .unwrap() else {
            panic!("unexpected stop")
        };
        assert_eq!(checkpoints, 4);
        assert_eq!(
            (
                namespaces.controls,
                namespaces.productions,
                namespaces.attestations,
                namespaces.bytes
            ),
            (1, 1, 0, namespace_bytes as u64)
        );
        assert_eq!(
            memory.retained_bytes(),
            32 + size_of_val(&namespaces) as u64
        );
        let ControlFlow::Continue(attestations) = verify_source_census(
            &*reader,
            &fixture.tables,
            SourcePartition::Attestations,
            &memory,
            || Ok(()),
        )
        .unwrap() else {
            panic!("unexpected stop")
        };
        assert_eq!(
            (
                attestations.controls,
                attestations.productions,
                attestations.attestations,
                attestations.bytes
            ),
            (0, 0, 1, attestation_bytes as u64)
        );
        assert_eq!(
            memory.retained_bytes(),
            32 + size_of_val(&namespaces) as u64 + size_of_val(&attestations) as u64
        );
        println!(
            "source_census_workspace_bytes={} writer={writing} result_bytes={}",
            admission.peak.get(),
            size_of_val(&namespaces)
        );
        drop(namespaces);
        drop(attestations);
        assert_eq!(memory.retained_bytes(), 32);
        assert!(
            reader
                .get(fixture.tables.catalog().unwrap(), b"guard released")
                .unwrap()
                .is_none()
        );
        drop(sibling);
    }
}

fn source_byte_counts(
    reader: &dyn StoreRead,
    fixture: &crate::derived::storage::editions::tests::item_fixture::ItemFixture,
) -> (usize, usize) {
    let namespace_bytes = fixture.source.namespace.identity().digest().len()
        + reader
            .get(
                fixture.tables.namespaces().unwrap(),
                fixture.source.namespace.identity().digest(),
            )
            .unwrap()
            .unwrap()
            .len()
        + fixture.source.key().len()
        + reader
            .get(fixture.tables.namespaces().unwrap(), &fixture.source.key())
            .unwrap()
            .unwrap()
            .len();
    let attestation_bytes = fixture.source.key().len()
        + reader
            .get(
                fixture.tables.attestations().unwrap(),
                &fixture.source.key(),
            )
            .unwrap()
            .unwrap()
            .len();
    (namespace_bytes, attestation_bytes)
}

fn assert_unowned_partition(partition: SourcePartition) {
    let fixture = item_fixture();
    let unowned = EditionLocation {
        edition: EditionIdentity::new(InputIdentity::of_content(b"unowned edition")),
        ..fixture.source
    };
    let table = match partition {
        SourcePartition::Namespaces => fixture.tables.namespaces().unwrap(),
        SourcePartition::Attestations => fixture.tables.attestations().unwrap(),
    };
    let mut writer = fixture.store.write().unwrap();
    let original = writer.get(table, &fixture.source.key()).unwrap().unwrap();
    writer.put(table, &unowned.key(), &original).unwrap();
    writer.commit().unwrap();
    for writing in [false, true] {
        let reader: Box<dyn StoreRead> = if writing {
            Box::new(fixture.store.write().unwrap())
        } else {
            Box::new(fixture.store.read().unwrap())
        };
        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let sibling = memory.reserve(32).unwrap();
        let failure =
            verify_source_census(&*reader, &fixture.tables, partition, &memory, || Ok(()))
                .unwrap_err();
        let JournalError::Derived(DerivedError::StoredRow(cause)) = &failure else {
            panic!("{failure:?}");
        };
        assert!(
            matches!(cause.downcast_ref::<ProductionOwnershipError>(),
            Some(ProductionOwnershipError::Unowned { location }) if *location == unowned),
            "{failure:?}"
        );
        assert_eq!(memory.retained_bytes(), 32);
        assert_eq!(
            reader.get(table, &unowned.key()).unwrap().unwrap(),
            original
        );
        drop(sibling);
    }
}

#[test]
fn unreferenced_productions_are_refused_even_with_valid_original_values() {
    assert_unowned_partition(SourcePartition::Namespaces);
}

#[test]
fn unreferenced_attestations_are_refused_even_with_valid_original_values() {
    assert_unowned_partition(SourcePartition::Attestations);
}

#[test]
fn a_control_cannot_hide_a_missing_forward_production() {
    let fixture = item_fixture();
    let mut writer = fixture.store.write().unwrap();
    writer
        .delete(fixture.tables.namespaces().unwrap(), &fixture.source.key())
        .unwrap();
    writer.commit().unwrap();
    for writing in [false, true] {
        let reader: Box<dyn StoreRead> = if writing {
            Box::new(fixture.store.write().unwrap())
        } else {
            Box::new(fixture.store.read().unwrap())
        };
        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let failure = verify_source_census(
            &*reader,
            &fixture.tables,
            SourcePartition::Namespaces,
            &memory,
            || Ok(()),
        )
        .unwrap_err();
        let JournalError::Derived(DerivedError::StoredRow(cause)) = &failure else {
            panic!("{failure:?}");
        };
        assert!(
            matches!(cause.downcast_ref::<SourceResolutionError>(),
            Some(SourceResolutionError::MissingProduction { location }) if *location == fixture.source),
            "{failure:?}"
        );
        assert_eq!(memory.retained_bytes(), 0);
    }
}

#[test]
fn census_result_admission_keeps_the_original_sibling_refusal() {
    let fixture = item_fixture();
    let reader = fixture.store.read().unwrap();
    let result = size_of::<ReservedSourceCensus<'_, '_, ResourceBounds>>() as u64;
    let bounds = ResourceBounds::builder().pass_memory_bytes(result).build();
    let memory = ScopedMemory::new(&bounds);
    let sibling = memory.reserve(1).unwrap();
    let mut calls = 0;
    let failure = verify_source_census(
        &reader,
        &fixture.tables,
        SourcePartition::Namespaces,
        &memory,
        || {
            calls += 1;
            Ok(())
        },
    )
    .unwrap_err();
    assert!(
        matches!(failure, JournalError::Derived(DerivedError::Bound(ResourceBoundError::LimitReached {
        bound: ResourceBound::PassMemory, limit, attempted,
    })) if limit == result && attempted == result + 1),
        "{failure:?}"
    );
    assert_eq!(calls, 0);
    assert_eq!(memory.retained_bytes(), 1);
    drop(sibling);
}
