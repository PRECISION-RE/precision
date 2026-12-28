use std::cell::Cell;
use std::ops::ControlFlow;

use precision_binary_model::{InputIdentity, StageAddress, VirtualAddress};
use precision_claims::{ClaimId, Element, NamespaceId};
use precision_resource_bounds::{ResourceBound, ResourceBoundError, ResourceBounds};
use precision_store::{Store, StoreWriter};
use precision_store_redb::RedbStore;

use super::*;
use crate::derived::storage::editions::identity::EditionIdentity;
use crate::derived::storage::editions::tests::index_fixture::{claim_item_key, expected_keys};
use crate::derived::storage::editions::tests::item_fixture::all_kinds_candidate;
use crate::derived::tests::support::{RecordingAdmission, RecordingBounds};
use crate::schema::FamilyGeneration;

fn source(edition: u8) -> EditionLocation {
    EditionLocation {
        namespace: NamespaceId::new(InputIdentity::from_digest([3; 32])),
        edition: EditionIdentity::new(InputIdentity::from_digest([edition; 32])),
    }
}

fn keys(source: EditionLocation, claim: ClaimId) -> (Vec<u8>, Vec<u8>, Vec<u8>) {
    let element = Element::new(
        InputIdentity::from_digest([8; 32]),
        StageAddress::RuntimeImage(VirtualAddress::new(u64::MAX)),
    );
    let (owner, index) = expected_keys(source, claim, &element);
    let item = claim_item_key(source, claim);
    (owner, index, item)
}

fn fixture(count: u8) -> (tempfile::TempDir, RedbStore, FamilyTables, u64, u64) {
    let directory = tempfile::tempdir().unwrap();
    let store = RedbStore::open(&directory.path().join("partition.redb")).unwrap();
    let tables = FamilyTables::of(FamilyGeneration::FIRST);
    let mut owner_bytes = 0;
    let mut element_bytes = 0;
    let mut writer = store.write().unwrap();
    for edition in [1, 2] {
        for ordinal in 0..count {
            let claim = ClaimId::from_digest([ordinal; 32]);
            let (owner, index, item) = keys(source(edition), claim);
            owner_bytes += owner.len() as u64;
            element_bytes += index.len() as u64;
            writer.put(tables.owners().unwrap(), &owner, &[]).unwrap();
            writer.put(tables.elements().unwrap(), &index, &[]).unwrap();
            writer
                .put(tables.items().unwrap(), &item, b"opaque oversized claim")
                .unwrap();
        }
    }
    writer.commit().unwrap();
    (directory, store, tables, owner_bytes, element_bytes)
}

#[test]
fn every_partition_row_keeps_its_source_and_releases_writer_guards_before_lookups() {
    let (_directory, store, tables, owner_bytes, element_bytes) = fixture(100);
    for writing in [false, true] {
        let reader: Box<dyn StoreRead> = if writing {
            Box::new(store.write().unwrap())
        } else {
            Box::new(store.read().unwrap())
        };
        let admission = RecordingAdmission {
            bounds: ResourceBounds::default(),
            peak: Cell::new(0),
        };
        let memory = ScopedMemory::new(&admission);
        let sibling = memory.reserve(32).unwrap();
        for (partition, expected) in [
            (IndexPartition::Owner, owner_bytes),
            (IndexPartition::Element, element_bytes),
        ] {
            let mut checked = 0;
            let mut observed = 0;
            let allocations = allocation_counter::measure(|| {
                let totals = verify_index_partition(
                    &*reader,
                    &tables,
                    partition,
                    &memory,
                    || {
                        checked += 1;
                        Ok(())
                    },
                    |actual| {
                        assert!([source(1), source(2)].contains(&actual));
                        assert!(matches!(
                            reader.visit(tables.items().unwrap(), b"probe", &mut |_, _| {
                                ControlFlow::Continue(())
                            })?,
                            precision_store::VisitOutcome::Absent
                                | precision_store::VisitOutcome::Exhausted
                        ));
                        observed += 1;
                        Ok(ControlFlow::Continue(()))
                    },
                )
                .unwrap();
                assert_eq!(totals, ControlFlow::Continue((200, expected)));
            });
            assert_eq!(checked, 200);
            assert_eq!(observed, 200);
            assert_eq!(memory.retained_bytes(), 32);
            assert!(allocations.bytes_max <= admission.peak.get() - 32);
            eprintln!(
                "partition={partition:?} workspace_peak_bytes={} heap_peak_bytes={}",
                admission.peak.get(),
                allocations.bytes_max
            );
        }
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
    }
}

#[test]
fn the_original_checkpoint_refuses_before_any_row_projection_or_source_lookup() {
    let (_directory, store, tables, _, _) = fixture(1);
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let sibling = memory.reserve(32).unwrap();
    let reader = store.read().unwrap();
    let expected = ResourceBoundError::LimitReached {
        bound: ResourceBound::PassTimeBudget,
        limit: 7,
        attempted: 8,
    };
    let mut effects = 0;
    assert!(matches!(
        verify_index_partition(
            &reader,
            &tables,
            IndexPartition::Element,
            &memory,
            || Err(DerivedError::Bound(expected).into()),
            |_| { effects += 1; Ok(ControlFlow::Continue(())) },
        ),
        Err(JournalError::Derived(DerivedError::Bound(actual))) if actual == expected
    ));
    assert_eq!(effects, 0);
    assert_eq!(memory.retained_bytes(), 32);
    drop(sibling);
}

#[test]
fn an_index_cannot_borrow_a_claim_from_a_different_complete_source() {
    let (_directory, store, tables, _, _) = fixture(1);
    let claim = ClaimId::from_digest([0; 32]);
    let (_, _, item) = keys(source(2), claim);
    let mut writer = store.write().unwrap();
    writer.delete(tables.items().unwrap(), &item).unwrap();
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    for partition in [IndexPartition::Owner, IndexPartition::Element] {
        assert!(matches!(
            verify_index_partition(&writer, &tables, partition, &memory, || Ok(()), |_| Ok(ControlFlow::Continue(()))),
            Err(JournalError::Derived(DerivedError::UnaccountedIndexRow { namespace }))
                if namespace == source(2).namespace
        ));
        assert_eq!(memory.retained_bytes(), 0);
    }
}

#[test]
fn malformed_keys_and_nonempty_values_keep_their_original_typed_causes() {
    let (_directory, store, tables, _, _) = fixture(1);
    let claim = ClaimId::from_digest([0; 32]);
    let (owner, element, _) = keys(source(1), claim);
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let mut writer = store.write().unwrap();
    for (partition, table, key) in [
        (IndexPartition::Owner, tables.owners().unwrap(), owner),
        (IndexPartition::Element, tables.elements().unwrap(), element),
    ] {
        writer.put(table, &key, b"x").unwrap();
        let failure = verify_index_partition(
            &writer,
            &tables,
            partition,
            &memory,
            || Ok(()),
            |_| Ok(ControlFlow::Continue(())),
        )
        .unwrap_err();
        let JournalError::Derived(DerivedError::StoredRow(cause)) = failure else {
            panic!("unexpected refusal: {failure:?}");
        };
        assert!(matches!(
            cause.downcast_ref::<EditionIndexKeyError>(),
            Some(EditionIndexKeyError::NonemptyValue { actual: 1 })
        ));
        writer.put(table, &key, &[]).unwrap();
        writer.put(table, &[], &[]).unwrap();
        let failure = verify_index_partition(
            &writer,
            &tables,
            partition,
            &memory,
            || Ok(()),
            |_| Ok(ControlFlow::Continue(())),
        )
        .unwrap_err();
        let JournalError::Derived(DerivedError::StoredRow(cause)) = failure else {
            panic!("unexpected refusal: {failure:?}");
        };
        assert!(matches!(
            cause.downcast_ref::<EditionIndexKeyError>(),
            Some(EditionIndexKeyError::Length { actual: 0, expected })
                if *expected == match partition {
                    IndexPartition::Owner => super::super::index_key::INDEX_SUFFIX_BYTES,
                    IndexPartition::Element => super::super::index_key::ELEMENT_LENGTH_BYTES,
                }
        ));
        writer.delete(table, &[]).unwrap();
        assert_eq!(memory.retained_bytes(), 0);
    }
}

#[test]
fn exact_submitted_element_reuses_its_proof_under_the_continuation_budget() {
    let candidate = all_kinds_candidate();
    let claim = &candidate.claims[0];
    let claims = std::slice::from_ref(claim);
    let location = source(1);
    let (_, key) = expected_keys(location, claim.id(), &claim.content().element());
    let admission = RecordingAdmission {
        bounds: ResourceBounds::default(),
        peak: Cell::new(0),
    };
    let memory = ScopedMemory::new(&admission);
    let ControlFlow::Continue(prepared) = IndexPartition::Element
        .prepare(&key, &[], &memory, Some((location, claims)))
        .unwrap()
    else {
        panic!("unexpected stop")
    };
    assert!(prepared.verified_candidate_row);
    assert_eq!(prepared.key.as_slice(), key);
    drop(prepared);
    assert_eq!(memory.retained_bytes(), 0);

    let limit = admission.peak.get();
    let bounds = ResourceBounds::builder().pass_memory_bytes(limit).build();
    let memory = ScopedMemory::new(&bounds);
    assert!(matches!(
        IndexPartition::Element.prepare(&key, &[], &memory, Some((location, claims))),
        Ok(ControlFlow::Continue(prepared)) if prepared.verified_candidate_row
    ));
    let ControlFlow::Continue(unmatched) = IndexPartition::Element
        .prepare(&key, &[], &memory, Some((source(2), claims)))
        .unwrap()
    else {
        panic!("unexpected stop")
    };
    assert!(!unmatched.verified_candidate_row);
    assert_eq!(unmatched.key.as_slice(), key);
    drop(unmatched);
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn old_and_next_continuations_share_the_original_exact_admission_boundary() {
    let (_directory, store, tables, _, _) = fixture(2);
    let reader = store.read().unwrap();
    for partition in [IndexPartition::Owner, IndexPartition::Element] {
        let admission = RecordingBounds::default();
        let memory = ScopedMemory::new(&admission);
        let sibling = memory.reserve(32).unwrap();
        let ControlFlow::Continue(expected) = verify_index_partition(
            &reader,
            &tables,
            partition,
            &memory,
            || Ok(()),
            |_| Ok(ControlFlow::Continue(())),
        )
        .unwrap() else {
            panic!("unexpected stop")
        };
        let peak = admission.peak.get();
        assert_eq!(memory.retained_bytes(), 32);
        drop(sibling);
        for limit in [peak - 1, peak] {
            let bounds = ResourceBounds::builder().pass_memory_bytes(limit).build();
            let memory = ScopedMemory::new(&bounds);
            let sibling = memory.reserve(32).unwrap();
            let actual = verify_index_partition(
                &reader,
                &tables,
                partition,
                &memory,
                || Ok(()),
                |_| Ok(ControlFlow::Continue(())),
            );
            if limit < peak {
                assert!(matches!(
                    actual,
                    Err(JournalError::Derived(DerivedError::Bound(ResourceBoundError::LimitReached {
                        bound: ResourceBound::PassMemory, limit: actual_limit, attempted,
                    }))) if actual_limit == limit && attempted == peak
                ));
            } else {
                assert_eq!(actual.unwrap(), ControlFlow::Continue(expected));
            }
            assert_eq!(memory.retained_bytes(), 32);
            drop(sibling);
            assert_eq!(memory.retained_bytes(), 0);
        }
    }
}

#[test]
fn a_completed_index_retains_only_its_continuation_key_before_the_next_row() {
    let (_directory, store, tables, _, _) = fixture(1);
    for writing in [false, true] {
        let reader: Box<dyn StoreRead> = if writing {
            Box::new(store.write().unwrap())
        } else {
            Box::new(store.read().unwrap())
        };
        let admission = RecordingAdmission {
            bounds: ResourceBounds::default(),
            peak: Cell::new(0),
        };
        let memory = ScopedMemory::new(&admission);
        let sibling = memory.reserve(32).unwrap();
        let mut checkpoints = Vec::new();
        let ControlFlow::Continue((count, _)) = verify_index_partition(
            &*reader,
            &tables,
            IndexPartition::Owner,
            &memory,
            || {
                checkpoints.push(memory.retained_bytes());
                Ok(())
            },
            |_| Ok(ControlFlow::Continue(())),
        )
        .unwrap() else {
            panic!("unexpected stop")
        };
        assert_eq!(count, 2);
        assert_eq!(checkpoints.len(), 2);
        assert_eq!(
            checkpoints[1] - checkpoints[0],
            size_of::<ReservedIndexKey<'_, '_, RecordingAdmission>>() as u64
        );
        assert_eq!(memory.retained_bytes(), 32);
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
    }
}
