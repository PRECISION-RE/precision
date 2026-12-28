use std::cell::Cell;

use precision_resource_bounds::ResourceBounds;
use precision_resource_bounds::ScopedMemory;
use precision_store::{Store, StoreRead, StoreWriter};

use super::*;
use crate::derived::storage::editions::tests::item_fixture::{ItemFixture, item_fixture};
use crate::derived::tests::support::RecordingAdmission;

const WORKSPACE_BYTES: u64 = 16 * 1024;

#[test]
fn both_redb_views_verify_the_item_partition_under_the_local_16_kib_limit() {
    let fixture = item_fixture();
    let recorded = fixture.recorded_measures();
    let bounds = ResourceBounds::builder().pass_memory_bytes(16_384).build();
    for writing in [false, true] {
        let reader: Box<dyn StoreRead> = if writing {
            Box::new(fixture.store.write().unwrap())
        } else {
            Box::new(fixture.store.read().unwrap())
        };
        let memory = ScopedMemory::new(&bounds);
        let sibling = memory.reserve(32).unwrap();
        let mut checkpoint = || Ok(());
        let ControlFlow::Continue(mut measured) = measure_items(
            &*reader,
            &fixture.tables,
            EditionSourceKey::Location(&fixture.source),
            &memory,
            &mut checkpoint,
        )
        .unwrap() else {
            panic!("measurement stopped")
        };
        let ControlFlow::Continue(Some(proof)) = validate_models(
            &*reader,
            &fixture.tables,
            EditionSourceKey::Location(&fixture.source),
            &[],
            &memory,
            &mut measured,
            &mut checkpoint,
        )
        .unwrap() else {
            panic!("validation did not prove the complete partition")
        };
        for source in [
            ClaimIndexSource::Full(&[]),
            ClaimIndexSource::Validated(&proof, &[]),
        ] {
            let checked = verify_claim_indexes(
                &*reader,
                &fixture.tables,
                EditionSourceKey::Location(&fixture.source),
                &source,
                &memory,
                &mut measured,
                &mut checkpoint,
            )
            .unwrap();
            assert_eq!(checked, ControlFlow::Continue(fixture.index_bytes));
            assert_eq!(measured.unverified, None);
            assert!(measured.bytes_verified);
        }
        drop(measured);
        assert_eq!(memory.retained_bytes(), 32);

        let header = memory
            .reserve(size_of::<NamespaceMeasures>() as u64)
            .unwrap();
        let ControlFlow::Continue(verified) = verify_item_partition(
            &*reader,
            &fixture.tables,
            fixture.source,
            Some(&recorded),
            &[],
            &memory,
            &mut checkpoint,
        )
        .unwrap() else {
            panic!("partition verification stopped")
        };
        assert_eq!(verified.counts, recorded.counts);
        assert_eq!(verified.digest, recorded.content_digest);
        assert_eq!(verified.bytes, recorded.bytes);
        assert_eq!(verified.memory, recorded.memory);
        assert_eq!(verified.unverified, None);
        assert!(verified.bytes_verified);
        drop(verified);
        drop(header);
        assert_eq!(memory.retained_bytes(), 32);
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
    }
}

#[test]
fn all_six_item_kinds_and_both_indexes_match_admitted_fixed_facts_on_readers_and_writers() {
    let fixture = item_fixture();
    let recorded = fixture.recorded_measures();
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
        let header = memory
            .reserve(size_of::<NamespaceMeasures>() as u64)
            .unwrap();
        let mut checkpoints = 0;
        let ControlFlow::Continue(measured) = verify_item_partition(
            &*reader,
            &fixture.tables,
            fixture.source,
            Some(&recorded),
            &[],
            &memory,
            &mut || {
                checkpoints += 1;
                Ok(())
            },
        )
        .unwrap() else {
            panic!("unexpected stop")
        };
        let row_checkpoints = 1 + 2 * fixture.counts.total() + fixture.counts.claims;
        assert!(
            checkpoints > row_checkpoints,
            "verification must check inside claim rows"
        );
        assert_eq!(measured.counts, recorded.counts);
        assert_eq!(measured.digest, recorded.content_digest);
        assert_eq!(measured.bytes, recorded.bytes);
        assert_eq!(measured.memory, recorded.memory);
        assert_eq!(measured.unverified, None);
        assert!(measured.bytes_verified);
        assert_eq!(
            memory.retained_bytes(),
            32 + size_of::<NamespaceMeasures>() as u64
                + size_of::<ReservedItemMeasures<'_, '_, RecordingAdmission>>() as u64
        );
        eprintln!(
            "complete_item_partition_workspace_bytes={} writer={writing}",
            admission.peak.get()
        );
        drop(measured);
        drop(header);
        assert_eq!(memory.retained_bytes(), 32);
        drop(sibling);
    }
}

#[test]
fn a_nonfitting_claim_keeps_the_complete_partition_scoped_under_the_original_account() {
    use crate::derived::storage::{NamespaceUnverified, UnverifiedFigure, UnverifiedOperation};

    let fixture = item_fixture();
    let recorded = fixture.recorded_measures();
    let reader = fixture.store.read().unwrap();
    let admission = RecordingAdmission {
        bounds: ResourceBounds::default(),
        peak: Cell::new(0),
    };
    let memory = ScopedMemory::new(&admission);
    let sibling = memory.reserve(32).unwrap();
    let header = memory
        .reserve(size_of::<NamespaceMeasures>() as u64)
        .unwrap();
    let ControlFlow::Continue(measured) = verify_item_partition(
        &reader,
        &fixture.tables,
        fixture.source,
        Some(&recorded),
        &[],
        &memory,
        &mut || Ok(()),
    )
    .unwrap() else {
        panic!("unexpected stop")
    };
    assert!(measured.bytes_verified);
    assert_eq!(measured.unverified, None);
    let peak = admission.peak.get();
    drop(measured);
    drop(header);
    drop(sibling);
    for limit in [peak - 1, peak] {
        let admission = RecordingAdmission {
            bounds: ResourceBounds::builder().pass_memory_bytes(limit).build(),
            peak: Cell::new(0),
        };
        let memory = ScopedMemory::new(&admission);
        let sibling = memory.reserve(32).unwrap();
        let header = memory
            .reserve(size_of::<NamespaceMeasures>() as u64)
            .unwrap();
        let ControlFlow::Continue(measured) = verify_item_partition(
            &reader,
            &fixture.tables,
            fixture.source,
            Some(&recorded),
            &[],
            &memory,
            &mut || Ok(()),
        )
        .unwrap() else {
            panic!("unexpected stop")
        };
        assert_eq!(measured.counts, recorded.counts);
        assert_eq!(measured.digest, recorded.content_digest);
        assert_eq!(measured.memory, recorded.memory);
        if limit == peak {
            assert_eq!(measured.bytes, recorded.bytes);
            assert!(measured.bytes_verified);
            assert_eq!(measured.unverified, None);
        } else {
            assert!(measured.bytes < recorded.bytes);
            assert!(!measured.bytes_verified);
            assert_eq!(
                measured.unverified,
                Some(NamespaceUnverified {
                    namespace: fixture.source.namespace,
                    operation: UnverifiedOperation::RowValidation,
                    limit,
                    figure: UnverifiedFigure::LowerBound(peak),
                })
            );
        }
        drop(measured);
        drop(header);
        assert_eq!(memory.retained_bytes(), 32);
        drop(sibling);
    }
}

fn remove_owner(fixture: &ItemFixture) {
    let mut writer = fixture.store.write().unwrap();
    writer
        .delete(fixture.tables.owners().unwrap(), &fixture.claim_owner)
        .unwrap();
    writer.commit().unwrap();
}

#[test]
fn unowned_census_checks_items_and_the_original_owner_index() {
    let fixture = item_fixture();
    let original = fixture.source.key();
    let bounds = ResourceBounds::builder()
        .pass_memory_bytes(WORKSPACE_BYTES)
        .build();
    let memory = ScopedMemory::new(&bounds);
    let sibling = memory.reserve(32).unwrap();
    {
        let reader = fixture.store.read().unwrap();
        let mut full_checks = 0;
        let mut census_checks = 0;
        let ControlFlow::Continue(full) = verify_item_partition_source(
            &reader,
            &fixture.tables,
            EditionSourceKey::Original(&original),
            None,
            &[],
            &memory,
            &mut || {
                full_checks += 1;
                Ok(())
            },
        )
        .unwrap() else {
            panic!("unexpected full stop")
        };
        assert!(full.unverified.is_none());
        drop(full);
        let ControlFlow::Continue(result) =
            verify_unowned_item_source(&reader, &fixture.tables, &original, &memory, &mut || {
                census_checks += 1;
                Ok::<(), std::convert::Infallible>(())
            })
            .unwrap()
        else {
            panic!("unexpected census stop")
        };
        let (scope, grant) = result.into_parts();
        assert!(scope.is_none());
        drop(grant);
        assert_eq!(census_checks, full_checks);
        assert_eq!(memory.retained_bytes(), 32);
    }
    remove_owner(&fixture);
    let reader = fixture.store.read().unwrap();
    let error =
        verify_unowned_item_source(&reader, &fixture.tables, &original, &memory, &mut || {
            Ok::<(), std::convert::Infallible>(())
        })
        .unwrap_err();
    assert!(matches!(
        error,
        JournalError::Derived(DerivedError::MissingIndexRow { namespace }) if namespace == fixture.source.namespace
    ));
    assert_eq!(memory.retained_bytes(), 32);
    drop(sibling);
}

#[test]
fn census_keeps_its_pass_stop_when_the_backend_refuses_after_the_visitor() {
    use precision_pass_host::PassStop;

    let fixture = item_fixture();
    let original = fixture.source.key();
    let reader = LateBusy {
        original: &original,
        visits: Cell::new(0),
    };
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let sibling = memory.reserve(32).unwrap();
    let mut checks = 0;
    let result =
        verify_unowned_item_source(&reader, &fixture.tables, &original, &memory, &mut || {
            checks += 1;
            if checks == 1 {
                Ok(())
            } else {
                Err(PassStop::DeadlineReached)
            }
        });
    assert!(matches!(
        result,
        Err(JournalError::Derived(DerivedError::Graph(
            PassStop::DeadlineReached
        )))
    ));
    assert_eq!(checks, 2);
    assert_eq!(reader.visits.get(), 1);
    assert_eq!(memory.retained_bytes(), 32);
    drop(sibling);
}

use precision_store::{
    EntryVisitor, KeyValue, StoreError, TableInspection, TableMetadataVisitor, TableName,
    VisitOutcome,
};
use std::ops::Bound;

struct LateBusy<'source> {
    original: &'source [u8; EDITION_KEY_BYTES],
    visits: Cell<usize>,
}

impl StoreRead for LateBusy<'_> {
    fn visit_table_metadata(
        &self,
        _: &mut TableMetadataVisitor<'_>,
    ) -> Result<VisitOutcome, StoreError> {
        panic!("census opens only the original item range")
    }

    fn visit(
        &self,
        _: TableName<'_>,
        _: &[u8],
        _: &mut EntryVisitor<'_>,
    ) -> Result<VisitOutcome, StoreError> {
        panic!("census must stop before an item lookup")
    }

    fn visit_range(
        &self,
        _: TableName<'_>,
        start: Bound<&[u8]>,
        end: Bound<&[u8]>,
        visitor: &mut EntryVisitor<'_>,
    ) -> Result<VisitOutcome, StoreError> {
        assert_eq!(start, Bound::Included(self.original.as_slice()));
        assert_eq!(end, Bound::Unbounded);
        self.visits.set(self.visits.get() + 1);
        assert!(visitor(self.original, b"record").is_break());
        Err(StoreError::Busy)
    }

    fn visit_last(
        &self,
        _: TableName<'_>,
        _: &mut EntryVisitor<'_>,
    ) -> Result<VisitOutcome, StoreError> {
        panic!("census must stop before a last item lookup")
    }

    fn get(&self, _: TableName<'_>, _: &[u8]) -> Result<Option<Vec<u8>>, StoreError> {
        panic!("census must stop before allocating a row")
    }

    fn scan_from(&self, _: TableName<'_>, _: &[u8], _: usize) -> Result<Vec<KeyValue>, StoreError> {
        panic!("census must stop before allocating a range")
    }

    fn scan_range(
        &self,
        _: TableName<'_>,
        _: &[u8],
        _: &[u8],
        _: usize,
    ) -> Result<Vec<KeyValue>, StoreError> {
        panic!("census must stop before allocating a range")
    }

    fn last(&self, _: TableName<'_>) -> Result<Option<KeyValue>, StoreError> {
        panic!("census must stop before allocating a row")
    }

    fn inspect_table(&self, _: TableName<'_>) -> Result<TableInspection, StoreError> {
        panic!("census opens only the original item range")
    }
}

#[test]
fn writer_proof_covers_exact_submissions_and_same_id_different_records() {
    use crate::derived::storage::editions::tests::item_fixture::all_kinds_candidate;
    use precision_claims::ClaimStatus;

    let fixture = item_fixture();
    let recorded = fixture.recorded_measures();
    let mut candidates = all_kinds_candidate().claims;
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let sibling = memory.reserve(32).unwrap();
    let mut writer = fixture.store.write().unwrap();

    let mut exact_checkpoints = 0;
    let ControlFlow::Continue(exact) = verify_item_partition(
        &writer,
        &fixture.tables,
        fixture.source,
        Some(&recorded),
        &candidates,
        &memory,
        &mut || {
            exact_checkpoints += 1;
            Ok(())
        },
    )
    .unwrap() else {
        panic!("exact writer verification stopped");
    };
    assert!(exact.bytes_verified);
    assert_eq!(exact.bytes, recorded.bytes);
    drop(exact);
    assert_eq!(memory.retained_bytes(), 32);

    let original_id = candidates[0].id();
    candidates[0] = candidates[0].clone().with_status(ClaimStatus::Retracted);
    // Status changes the canonical record while leaving the Claim identity and key intact.
    assert_eq!(candidates[0].id(), original_id);
    let mut mixed_checkpoints = 0;
    let ControlFlow::Continue(verified) = verify_item_partition(
        &writer,
        &fixture.tables,
        fixture.source,
        Some(&recorded),
        &candidates,
        &memory,
        &mut || {
            mixed_checkpoints += 1;
            Ok(())
        },
    )
    .unwrap() else {
        panic!("writer verification stopped");
    };
    assert!(verified.bytes_verified);
    assert_eq!(verified.unverified, None);
    assert_eq!(verified.bytes, recorded.bytes);
    assert_eq!(verified.digest, recorded.content_digest);
    assert!(exact_checkpoints < mixed_checkpoints);
    drop(verified);
    assert_eq!(memory.retained_bytes(), 32);

    writer
        .delete(fixture.tables.owners().unwrap(), &fixture.claim_owner)
        .unwrap();
    let error = verify_item_partition(
        &writer,
        &fixture.tables,
        fixture.source,
        Some(&recorded),
        &candidates,
        &memory,
        &mut || Ok(()),
    )
    .unwrap_err();
    assert!(
        matches!(error, JournalError::Derived(DerivedError::MissingIndexRow { namespace })
        if namespace == fixture.source.namespace),
        "{error:?}"
    );
    assert_eq!(memory.retained_bytes(), 32);
    drop(sibling);
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn the_complete_original_digest_precedes_malformed_models_and_missing_indexes() {
    let fixture = item_fixture();
    let recorded = fixture.recorded_measures();
    let mut key = fixture.source.key().to_vec();
    key.push(4);
    key.extend_from_slice(&0_u64.to_be_bytes());
    let mut writer = fixture.store.write().unwrap();
    writer
        .put(fixture.tables.items().unwrap(), &key, b"{")
        .unwrap();
    writer.commit().unwrap();
    remove_owner(&fixture);
    let reader = fixture.store.read().unwrap();
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let sibling = memory.reserve(32).unwrap();
    let error = verify_item_partition(
        &reader,
        &fixture.tables,
        fixture.source,
        Some(&recorded),
        &[],
        &memory,
        &mut || Ok(()),
    )
    .unwrap_err();
    assert!(
        matches!(error, JournalError::Derived(DerivedError::ContentDigestMismatch { namespace, expected, actual }) if namespace == fixture.source.namespace && expected == fixture.digest && *actual != expected)
    );
    assert_eq!(memory.retained_bytes(), 32);
    drop(sibling);
}

#[test]
fn known_counts_precede_mapping_and_index_failures() {
    let fixture = item_fixture();
    let mut recorded = fixture.recorded_measures();
    recorded.counts.claims += 1;
    recorded.mapping_present = true;
    remove_owner(&fixture);
    let reader = fixture.store.read().unwrap();
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let error = verify_item_partition(
        &reader,
        &fixture.tables,
        fixture.source,
        Some(&recorded),
        &[],
        &memory,
        &mut || Ok(()),
    )
    .unwrap_err();
    assert!(
        matches!(error, JournalError::Derived(DerivedError::IncompleteNamespace { namespace }) if namespace == fixture.source.namespace)
    );
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn known_mapping_evidence_consistency_precedes_index_failure() {
    let fixture = item_fixture();
    let mut recorded = fixture.recorded_measures();
    recorded.mapping_present = true;
    remove_owner(&fixture);
    let reader = fixture.store.read().unwrap();
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let error = verify_item_partition(
        &reader,
        &fixture.tables,
        fixture.source,
        Some(&recorded),
        &[],
        &memory,
        &mut || Ok(()),
    )
    .unwrap_err();
    assert!(
        matches!(error, JournalError::Derived(DerivedError::EvidenceMemoInconsistent { namespace }) if namespace == fixture.source.namespace)
    );
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn the_original_missing_index_precedes_false_byte_measures() {
    let fixture = item_fixture();
    let mut recorded = fixture.recorded_measures();
    recorded.bytes += 1;
    remove_owner(&fixture);
    let reader = fixture.store.read().unwrap();
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let error = verify_item_partition(
        &reader,
        &fixture.tables,
        fixture.source,
        Some(&recorded),
        &[],
        &memory,
        &mut || Ok(()),
    )
    .unwrap_err();
    assert!(
        matches!(error, JournalError::Derived(DerivedError::MissingIndexRow { namespace }) if namespace == fixture.source.namespace)
    );
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn exact_byte_and_value_memory_mismatches_keep_their_original_typed_figures() {
    let fixture = item_fixture();
    let reader = fixture.store.read().unwrap();
    let bounds = ResourceBounds::default();
    for byte_mismatch in [true, false] {
        let mut recorded = fixture.recorded_measures();
        if byte_mismatch {
            recorded.bytes += 1;
        } else {
            recorded.memory += 1;
        }
        let memory = ScopedMemory::new(&bounds);
        let error = verify_item_partition(
            &reader,
            &fixture.tables,
            fixture.source,
            Some(&recorded),
            &[],
            &memory,
            &mut || Ok(()),
        )
        .unwrap_err();
        let (measure, actual, expected) = if byte_mismatch {
            (
                "byte total",
                fixture.item_bytes + fixture.index_bytes,
                recorded.bytes,
            )
        } else {
            ("retained memory", fixture.memory, recorded.memory)
        };
        assert!(
            matches!(error, JournalError::Derived(DerivedError::NamespaceMeasureMismatch { namespace, measure: named, recorded: claimed, walked }) if namespace == fixture.source.namespace && named == measure && claimed == expected && walked == actual)
        );
        assert_eq!(memory.retained_bytes(), 0);
    }
}
