use precision_resource_bounds::{ResourceBound, ResourceBoundError, ResourceBounds};
use precision_store::{Store, StoreRead};

use super::*;
use crate::derived::storage::editions::tests::item_fixture::item_fixture;

const WORKSPACE_BYTES: u64 = 16 * 1024;

#[test]
fn actual_cursor_entries_refuse_unadmitted_sources_before_any_observation_is_delivered() {
    let fixture = item_fixture();
    fixture.install_catalogue();
    for writing in [false, true] {
        let reader: Box<dyn StoreRead> = if writing {
            Box::new(fixture.store.write().unwrap())
        } else {
            Box::new(fixture.store.read().unwrap())
        };
        let bounds = ResourceBounds::builder().pass_memory_bytes(0).build();
        let namespace = fixture.source.namespace;
        let mut visited = 0;
        let failures = [
            read_claims(&*reader, &fixture.tables, namespace, &bounds).unwrap_err(),
            read_observations(&*reader, &fixture.tables, namespace, &bounds).unwrap_err(),
            visit_observations(
                &*reader,
                &fixture.tables,
                namespace,
                fixture.counts.reads,
                &bounds,
                |_| {
                    visited += 1;
                    Ok(())
                },
            )
            .unwrap_err(),
        ];
        for failure in failures {
            assert!(matches!(failure, JournalError::Derived(DerivedError::Bound(
                ResourceBoundError::LimitReached { bound: ResourceBound::PassMemory, limit: 0, attempted }
            )) if attempted > 0));
        }
        assert_eq!(visited, 0);
    }
}

#[test]
fn raised_cursor_admission_reads_the_complete_observed_partition_and_preserves_visitor_failures() {
    let fixture = item_fixture();
    fixture.install_catalogue();
    for writing in [false, true] {
        let reader: Box<dyn StoreRead> = if writing {
            Box::new(fixture.store.write().unwrap())
        } else {
            Box::new(fixture.store.read().unwrap())
        };
        let bounds = ResourceBounds::builder()
            .pass_memory_bytes(WORKSPACE_BYTES)
            .build();
        let namespace = fixture.source.namespace;
        let ControlFlow::Continue(claims) =
            read_claims(&*reader, &fixture.tables, namespace, &bounds).unwrap()
        else {
            panic!("claim cursor stopped");
        };
        assert_eq!(claims.len() as u64, fixture.counts.claims);
        let ControlFlow::Continue(reads) =
            read_observations(&*reader, &fixture.tables, namespace, &bounds).unwrap()
        else {
            panic!("observation cursor stopped");
        };
        assert_eq!(reads.len() as u64, fixture.counts.reads);
        let mut visited = Vec::new();
        let completed = visit_observations(
            &*reader,
            &fixture.tables,
            namespace,
            fixture.counts.reads,
            &bounds,
            |read| {
                visited.push(read);
                Ok(())
            },
        )
        .unwrap();
        assert!(completed.is_continue());
        assert_eq!(visited, reads);
        assert!(
            matches!(visit_observations(&*reader, &fixture.tables, namespace,
            fixture.counts.reads + 1, &bounds, |_| Ok(())),
            Err(JournalError::Derived(DerivedError::IncompleteNamespace { namespace: actual })) if actual == namespace)
        );
        let expected = ResourceBoundError::LimitReached {
            bound: ResourceBound::PassTimeBudget,
            limit: 7,
            attempted: 8,
        };
        let mut visited = 0;
        let failure = visit_observations(
            &*reader,
            &fixture.tables,
            namespace,
            fixture.counts.reads,
            &bounds,
            |_| {
                visited += 1;
                Err(DerivedError::Bound(expected).into())
            },
        )
        .unwrap_err();
        assert!(
            matches!(failure, JournalError::Derived(DerivedError::Bound(actual)) if actual == expected)
        );
        assert_eq!(visited, 1);
    }
}

#[test]
fn an_indexed_claim_must_fit_the_remaining_bytes_before_decode() {
    use crate::derived::storage::editions::tests::item_fixture::item_fixture_with_unknown_claim_member;

    let fixture = item_fixture_with_unknown_claim_member();
    let reader = fixture.store.read().unwrap();
    let (source, index) = EditionIndexKey::read_owner(&fixture.claim_owner).unwrap();
    let key = EditionItemKeyBytes::new(source, RowKind::Claim, index.claim()).unwrap();
    let bytes = reader
        .get(fixture.tables.items().unwrap(), key.as_slice())
        .unwrap()
        .unwrap();
    let limit = u64::try_from(bytes.len()).unwrap();
    let bounds = ResourceBounds::builder().pass_memory_bytes(limit).build();
    let read = |retained: &mut u64| {
        read_indexed_claim(&reader, &fixture.tables, source, &index, &bounds, retained)
    };

    // The malformed row fits alone. Even one byte still held from a prior claim changes the refusal.
    let mut retained = 1;
    assert!(matches!(
        read(&mut retained),
        Err(JournalError::Derived(DerivedError::Bound(ResourceBoundError::LimitReached {
            bound: ResourceBound::PassMemory,
            limit: ceiling,
            attempted,
        }))) if ceiling == limit && attempted == limit + 1
    ));
    assert_eq!(retained, 1);
    retained = 0;
    assert!(matches!(
        read(&mut retained),
        Err(JournalError::Derived(DerivedError::Encoding(_)))
    ));
}
