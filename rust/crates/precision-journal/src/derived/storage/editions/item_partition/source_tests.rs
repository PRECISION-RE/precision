use std::cell::Cell;

use precision_resource_bounds::ResourceBounds;
use precision_resource_bounds::ScopedMemory;
use precision_store::{Store, StoreRead};

use super::*;
use crate::NamespaceSource;
use crate::derived::storage::editions::index_partition::{IndexPartition, verify_index_partition};
use crate::derived::storage::editions::resolve::read_production_facts;
use crate::derived::storage::editions::tests::item_fixture::{ItemFixture, item_fixture};
use crate::derived::tests::support::RecordingAdmission;

const WORKSPACE_BYTES: u64 = 16 * 1024;

/// Walks both index partitions and requires the rows of every claim, without a change of the retained account.
fn assert_index_partitions(
    reader: &dyn StoreRead,
    fixture: &ItemFixture,
    memory: &ScopedMemory<'_, RecordingAdmission>,
) {
    const OWNER_KEY_BYTES: u64 = 96;

    let retained = memory.retained_bytes();
    let mut source_checks = 0;
    for partition in [IndexPartition::Owner, IndexPartition::Element] {
        let ControlFlow::Continue((count, bytes)) = verify_index_partition(
            reader,
            &fixture.tables,
            partition,
            memory,
            || Ok(()),
            |location| {
                assert_eq!(location, fixture.source);
                source_checks += 1;
                Ok(ControlFlow::Continue(()))
            },
        )
        .unwrap() else {
            panic!("unexpected stop")
        };
        assert_eq!(count, fixture.counts.claims);
        let owners = fixture.counts.claims * OWNER_KEY_BYTES;
        assert_eq!(
            bytes,
            match partition {
                IndexPartition::Owner => owners,
                IndexPartition::Element => fixture.index_bytes - owners,
            }
        );
        assert_eq!(memory.retained_bytes(), retained);
    }
    assert_eq!(source_checks, fixture.counts.claims * 2);
}

#[test]
fn resolved_sources_validate_all_actual_items_without_a_fresh_account_or_nested_writer_guard() {
    let fixture = item_fixture();
    for writing in [false, true] {
        let reader: Box<dyn StoreRead> = if writing {
            Box::new(fixture.store.write().unwrap())
        } else {
            Box::new(fixture.store.read().unwrap())
        };
        let admission = RecordingAdmission {
            bounds: ResourceBounds::builder()
                .pass_memory_bytes(WORKSPACE_BYTES)
                .build(),
            peak: Cell::new(0),
        };
        let memory = ScopedMemory::new(&admission);
        let sibling = memory.reserve(32).unwrap();
        let ControlFlow::Continue(Some(facts)) = read_production_facts(
            &*reader,
            &fixture.tables,
            fixture.source.namespace,
            NamespaceSource::Observed,
            &memory,
        )
        .unwrap() else {
            panic!("expected production facts without a stop")
        };
        assert_eq!(facts.location, fixture.source);
        assert!(!facts.current());
        let planning = facts.planning_facts();
        assert!(!planning.current);
        assert_eq!(
            planning.retention.entries,
            fixture.counts.claims + fixture.counts.reads
        );
        assert_eq!(planning.retention.memory, fixture.memory);
        let source_bytes = memory.retained_bytes();
        let mut checkpoints = 0;
        let ControlFlow::Continue(measured) = facts
            .verify_items(&*reader, &mut || {
                checkpoints += 1;
                Ok(())
            })
            .unwrap()
        else {
            panic!("unexpected stop")
        };
        let row_checkpoints = 1 + 2 * fixture.counts.total() + fixture.counts.claims;
        assert!(
            checkpoints > row_checkpoints,
            "resolved sources must check inside claim rows"
        );
        assert_eq!(measured.counts, fixture.counts);
        assert_eq!(measured.digest, fixture.digest);
        assert_eq!(measured.bytes, fixture.item_bytes + fixture.index_bytes);
        assert_eq!(measured.memory, fixture.memory);
        assert_eq!(measured.unverified, None);
        assert!(measured.bytes_verified);
        assert_eq!(
            memory.retained_bytes(),
            source_bytes + size_of::<ReservedItemMeasures<'_, '_, RecordingAdmission>>() as u64
        );
        assert_index_partitions(&*reader, &fixture, &memory);
        assert_eq!(
            read_production_facts(
                &*reader,
                &fixture.tables,
                fixture.source.namespace,
                NamespaceSource::Confirmed,
                &memory
            )
            .unwrap()
            .map_continue(|value| value.map(|_| ())),
            ControlFlow::Continue(None)
        );
        eprintln!(
            "resolved_complete_items_workspace_bytes={} retained_source_bytes={} writer={writing}",
            admission.peak.get(),
            source_bytes - 32
        );
        drop(measured);
        assert_eq!(memory.retained_bytes(), source_bytes);
        drop(facts);
        assert_eq!(memory.retained_bytes(), 32);
        drop(sibling);
    }
}
