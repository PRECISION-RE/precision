use std::cell::Cell;
use std::num::NonZeroU64;

use precision_binary_model::InputIdentity;
use precision_claims::NamespaceId;
use precision_resource_bounds::{ResourceBound, ResourceBoundError, ResourceBounds};
use precision_store::{Store, StoreWriter};
use precision_store_redb::RedbStore;

use super::*;
use crate::constants::STATE_TABLE;
use crate::schema::{FamilyGeneration, LayoutDirectoryError, NamespaceFence};

#[test]
fn an_empty_fence_census_borrows_the_view_without_a_fence_grant() {
    let scratch = tempfile::tempdir().unwrap();
    let store = RedbStore::open(&scratch.path().join("empty-fences.redb")).unwrap();
    let reader = store.read().unwrap();
    let bounds = ResourceBounds::builder().pass_memory_bytes(32).build();
    let memory = ScopedMemory::new(&bounds);
    let sibling = memory.reserve(32).unwrap();
    let result = ScopedFences::with_read_in(&reader, &memory, &|| Ok(()), |fences| {
        assert_eq!(memory.retained_bytes(), 32);
        assert_eq!(fences.record_bytes(), 0);
        assert_eq!(
            fences.rows_of(FamilyGeneration::FIRST).unwrap(),
            crate::derived::storage::generation::fences::FencedRows::default()
        );
        Ok(ControlFlow::Continue(7))
    })
    .unwrap();
    assert_eq!(result, ControlFlow::Continue(7));
    let stopped = ScopedFences::read_existing(&reader, &memory, &mut || Ok(ControlFlow::Break(())));
    assert!(matches!(stopped, Ok(ControlFlow::Break(()))));
    let refused = ScopedFences::read_existing(&reader, &memory, &mut || {
        Err(JournalError::ResourceAdmission(
            ResourceBoundError::LimitReached {
                bound: ResourceBound::PassTimeBudget,
                limit: 41,
                attempted: 42,
            },
        ))
    });
    assert!(matches!(
        refused,
        Err(JournalError::ResourceAdmission(
            ResourceBoundError::LimitReached {
                bound: ResourceBound::PassTimeBudget,
                limit: 41,
                attempted: 42,
            }
        ))
    ));
    assert_eq!(memory.retained_bytes(), 32);
    drop(sibling);
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn routed_fences_admit_growth_and_preserve_records_and_refusals() {
    const SIBLING_BYTES: u64 = 17;
    let scratch = tempfile::tempdir().unwrap();
    let store = RedbStore::open(&scratch.path().join("fences.redb")).unwrap();
    let first = FamilyGeneration::FIRST;
    let next = FamilyGeneration::new(NonZeroU64::new(2).unwrap());
    let early = InputIdentity::from_digest([0x11; 32]);
    let late = InputIdentity::from_digest([0xef; 32]);
    // Physical order interleaves generations and repeats one namespace.
    let records = [
        (early, first, NamespaceFence::of(first, 13, 3, 2, 1)),
        (early, next, NamespaceFence::of(next, 41, 11, 7, 5)),
        (late, first, NamespaceFence::of(first, 29, 17, 13, 11)),
    ];
    let record_bytes = seed_ordered_fences(&store, &records);
    let reader = store.read().unwrap();
    let frame = size_of::<ScopedFences<'_, '_, ResourceBounds>>() as u64;
    let row = size_of::<FenceRecord>() as u64;
    let retained = SIBLING_BYTES + frame + 4 * row;
    // The last growth holds the old capacity (two rows) and one decoded row.
    let exact = retained + 3 * row;
    for limit in [exact - 1, exact] {
        let bounds = ResourceBounds::builder().pass_memory_bytes(limit).build();
        let memory = ScopedMemory::new(&bounds);
        let sibling = memory.reserve(SIBLING_BYTES).unwrap();
        let result = ScopedFences::read(&reader, &memory, &|| Ok(()));
        if limit < exact {
            assert!(
                matches!(result, Err(JournalError::Derived(DerivedError::Bound(
                ResourceBoundError::LimitReached { bound: ResourceBound::PassMemory, limit: actual, attempted }
            ))) if actual == limit && attempted == exact)
            );
        } else {
            let fences = result
                .unwrap()
                .continue_value()
                .expect("the whole fence scan completes");
            let view = fences.view();
            for (namespace, generation, _) in records {
                assert!(view.contains(generation, NamespaceId::new(namespace)));
            }
            assert!(!view.contains(next, NamespaceId::new(late)));
            let total = view.rows_of(first).unwrap();
            assert_eq!(
                (
                    total.header_bytes,
                    total.items,
                    total.owners,
                    total.elements
                ),
                (42, 20, 15, 12)
            );
            let total = view.rows_of(next).unwrap();
            assert_eq!(
                (
                    total.header_bytes,
                    total.items,
                    total.owners,
                    total.elements
                ),
                (41, 11, 7, 5)
            );
            assert_eq!(view.record_bytes(), record_bytes);
            assert_eq!(memory.retained_bytes(), retained);
            drop(fences);
        }
        assert_eq!(memory.retained_bytes(), SIBLING_BYTES);
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
    }
    drop(reader);

    assert_bad_fence_refused(&store, late, first, records.len(), exact, SIBLING_BYTES);
}

fn seed_ordered_fences(
    store: &RedbStore,
    records: &[(InputIdentity, FamilyGeneration, NamespaceFence)],
) -> u64 {
    let mut writer = store.write().unwrap();
    let mut record_bytes = 0;
    for (namespace, generation, fence) in records.iter().copied().rev() {
        let key = NamespaceFence::key_array(namespace.digest(), generation);
        let value = fence.encode();
        writer.put(STATE_TABLE, &key, &value).unwrap();
        record_bytes += (key.len() + value.len()) as u64;
    }
    writer.commit().unwrap();
    record_bytes
}

fn assert_bad_fence_refused(
    store: &RedbStore,
    late: InputIdentity,
    first: FamilyGeneration,
    record_count: usize,
    exact: u64,
    sibling_bytes: u64,
) {
    let mut writer = store.write().unwrap();
    let key = NamespaceFence::key_array(late.digest(), first);
    writer.put(STATE_TABLE, &key, &[7]).unwrap();
    let bounds = ResourceBounds::builder()
        .pass_memory_bytes(exact - 1)
        .build();
    let memory = ScopedMemory::new(&bounds);
    let _sibling = memory.reserve(sibling_bytes).unwrap();
    let visits = Cell::new(0);
    let refused = ScopedFences::read(&writer, &memory, &|| {
        visits.set(visits.get() + 1);
        if visits.get() == record_count + 1 {
            return Err(JournalError::ResourceAdmission(
                ResourceBoundError::LimitReached {
                    bound: ResourceBound::PassTimeBudget,
                    limit: 41,
                    attempted: 42,
                },
            ));
        }
        Ok(())
    });
    assert!(matches!(
        refused,
        Err(JournalError::ResourceAdmission(
            ResourceBoundError::LimitReached {
                bound: ResourceBound::PassTimeBudget,
                limit: 41,
                attempted: 42,
            }
        ))
    ));
    assert_eq!(memory.retained_bytes(), sibling_bytes);
    let refused = ScopedFences::read(&writer, &memory, &|| Ok(()));
    assert!(matches!(
        refused,
        Err(JournalError::NamespaceFenceRefused {
            source: LayoutDirectoryError::UnknownVersion { version: 7 },
        })
    ));
    assert_eq!(memory.retained_bytes(), sibling_bytes);
}
