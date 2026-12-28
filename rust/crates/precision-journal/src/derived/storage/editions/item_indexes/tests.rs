use std::cell::Cell;

use precision_project_format::encode_record;
use precision_resource_bounds::ResourceBounds;
use precision_resource_bounds::ScopedMemory;
use precision_store::{
    EntryVisitor, KeyValue, Store, StoreError, StoreRead, StoreWriter, TableInspection,
    TableMetadataVisitor, TableName, VisitOutcome,
};

use super::*;
use crate::derived::storage::editions::item_measures::measure_items;
use crate::derived::storage::editions::item_models::validate_models;
use crate::derived::storage::editions::location::EditionLocation;
use crate::derived::storage::editions::tests::index_fixture::{claim_item_key, expected_keys};
use crate::derived::storage::editions::tests::item_fixture::{item_fixture, large_comment_claim};
use crate::derived::tests::support::RecordingAdmission;

const REPLAY_WORKSPACE_BYTES: u64 = 16 * 1024;

use crate::derived::storage::editions::claim_fixtures;

#[test]
fn validated_claim_indexes_reuse_the_same_view_and_original_account() {
    let fixture = item_fixture();
    for writing in [false, true] {
        let reader: Box<dyn StoreRead> = if writing {
            Box::new(fixture.store.write().unwrap())
        } else {
            Box::new(fixture.store.read().unwrap())
        };
        let admission = RecordingAdmission {
            bounds: ResourceBounds::builder()
                .pass_memory_bytes(REPLAY_WORKSPACE_BYTES)
                .build(),
            peak: Cell::new(0),
        };
        let memory = ScopedMemory::new(&admission);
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
        admission.peak.set(memory.retained_bytes());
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
            panic!("model validation failed to prove the complete partition")
        };
        let other_memory = ScopedMemory::new(&admission);
        assert!(!proof.covers(
            &*reader,
            &fixture.tables,
            EditionSourceKey::Location(&fixture.source),
            &other_memory
        ));
        let retained = memory.retained_bytes();
        let model_peak = admission.peak.replace(retained);
        let full = verify_claim_indexes(
            &*reader,
            &fixture.tables,
            EditionSourceKey::Location(&fixture.source),
            &ClaimIndexSource::Full(&[]),
            &memory,
            &mut measured,
            &mut checkpoint,
        )
        .unwrap();
        let full_peak = admission.peak.replace(retained);
        let reused = verify_claim_indexes(
            &*reader,
            &fixture.tables,
            EditionSourceKey::Location(&fixture.source),
            &ClaimIndexSource::Validated(&proof, &[]),
            &memory,
            &mut measured,
            &mut checkpoint,
        )
        .unwrap();
        let reused_peak = admission.peak.get();

        assert_eq!(reused, full);
        assert_eq!(reused, ControlFlow::Continue(fixture.index_bytes));
        assert!(measured.unverified.is_none());
        assert!(measured.bytes_verified);
        assert!(
            reused_peak < full_peak,
            "reused {reused_peak}, full {full_peak}"
        );
        assert!(
            reused_peak <= REPLAY_WORKSPACE_BYTES,
            "validated index workspace {reused_peak}"
        );
        assert!(
            full_peak <= REPLAY_WORKSPACE_BYTES,
            "full index workspace {full_peak}"
        );
        eprintln!(
            "validated_claim_index_peak={reused_peak} full_peak={full_peak} writer={writing}"
        );
        eprintln!("catalogue_claim_model_peak={model_peak} writer={writing}");
        assert_eq!(memory.retained_bytes(), retained);
        drop(measured);
        assert_eq!(memory.retained_bytes(), 32);
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
    }
}

#[test]
fn full_index_replay_rejects_a_canonical_claim_under_another_item_key() {
    let fixture = item_fixture();
    let claims = claim_fixtures::identity::identity_claims();
    let physical = claims[0].0.id();
    let replacement = &claims[1].0;
    assert_ne!(physical, replacement.id());
    let mut writer = fixture.store.write().unwrap();
    writer
        .put(
            fixture.tables.items().unwrap(),
            &claim_item_key(fixture.source, physical),
            &encode_record(replacement).unwrap(),
        )
        .unwrap();
    writer.commit().unwrap();

    for writing in [false, true] {
        let reader: Box<dyn StoreRead> = if writing {
            Box::new(fixture.store.write().unwrap())
        } else {
            Box::new(fixture.store.read().unwrap())
        };
        let admission = RecordingAdmission {
            bounds: ResourceBounds::builder()
                .pass_memory_bytes(REPLAY_WORKSPACE_BYTES)
                .build(),
            peak: Cell::new(0),
        };
        let memory = ScopedMemory::new(&admission);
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
        let error = verify_claim_indexes(
            &*reader,
            &fixture.tables,
            EditionSourceKey::Location(&fixture.source),
            &ClaimIndexSource::Full(&[]),
            &memory,
            &mut measured,
            &mut checkpoint,
        )
        .unwrap_err();
        assert!(matches!(
            error,
            JournalError::Derived(DerivedError::RowKeyMismatch { namespace })
                if namespace == fixture.source.namespace
        ));
        drop(measured);
        assert_eq!(memory.retained_bytes(), 32);
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
    }
}

#[test]
fn complete_claims_use_both_indexes_after_the_reader_or_writer_range_guard_ends() {
    let fixture = item_fixture();
    let claims = claim_fixtures::identity::identity_claims();
    assert_eq!(claims.len() as u64, fixture.counts.claims);
    for (claim, expected) in claims {
        assert_eq!(claim.id().to_string(), expected);
    }
    for writing in [false, true] {
        let reader: Box<dyn StoreRead> = if writing {
            Box::new(fixture.store.write().unwrap())
        } else {
            Box::new(fixture.store.read().unwrap())
        };
        let admission = RecordingAdmission {
            bounds: ResourceBounds::builder().pass_memory_bytes(4096).build(),
            peak: Cell::new(0),
        };
        let memory = ScopedMemory::new(&admission);
        let sibling = memory.reserve(32).unwrap();
        let checkpoints = Cell::new(0_u64);
        let mut checkpoint = || {
            checkpoints.set(checkpoints.get() + 1);
            Ok(())
        };
        let ControlFlow::Continue(mut measured) = measure_items(
            &*reader,
            &fixture.tables,
            EditionSourceKey::Location(&fixture.source),
            &memory,
            &mut checkpoint,
        )
        .unwrap() else {
            panic!("unexpected stop")
        };
        let measured_checkpoints = checkpoints.get();
        assert!(
            validate_models(
                &*reader,
                &fixture.tables,
                EditionSourceKey::Location(&fixture.source),
                &[],
                &memory,
                &mut measured,
                &mut checkpoint,
            )
            .unwrap()
            .is_continue()
        );
        let model_checkpoints = checkpoints.get();
        let ControlFlow::Continue(indexed) = verify_claim_indexes(
            &*reader,
            &fixture.tables,
            EditionSourceKey::Location(&fixture.source),
            &ClaimIndexSource::Full(&[]),
            &memory,
            &mut measured,
            &mut checkpoint,
        )
        .unwrap() else {
            panic!("unexpected stop")
        };
        assert_eq!(indexed, fixture.index_bytes);
        assert!(measured_checkpoints > 0);
        assert!(model_checkpoints - measured_checkpoints >= fixture.counts.claims);
        assert!(checkpoints.get() - model_checkpoints >= fixture.counts.claims);
        assert!(admission.peak.get() <= 4096);
        assert_eq!(measured.unverified, None);
        assert!(measured.bytes_verified);
        assert_eq!(
            memory.retained_bytes(),
            32 + size_of::<ReservedItemMeasures<'_, '_, RecordingAdmission>>() as u64
        );
        eprintln!(
            "claim_indexes={} workspace_peak_bytes={} writer={writing}",
            fixture.counts.claims,
            admission.peak.get()
        );
        drop(measured);
        assert_eq!(memory.retained_bytes(), 32);
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
    }
}

struct ClaimRangeObserver<'view, Observe> {
    reader: &'view dyn StoreRead,
    source: EditionLocation,
    observe: Observe,
}

impl<Observe: Fn()> StoreRead for ClaimRangeObserver<'_, Observe> {
    fn has_stable_read_view(&self) -> bool {
        self.reader.has_stable_read_view()
    }

    fn visit(
        &self,
        table: TableName<'_>,
        key: &[u8],
        visitor: &mut EntryVisitor<'_>,
    ) -> Result<VisitOutcome, StoreError> {
        self.reader.visit(table, key, visitor)
    }

    fn visit_range(
        &self,
        table: TableName<'_>,
        start: Bound<&[u8]>,
        end: Bound<&[u8]>,
        visitor: &mut EntryVisitor<'_>,
    ) -> Result<VisitOutcome, StoreError> {
        self.reader
            .visit_range(table, start, end, &mut |key, value| {
                if EditionItemKey::read(key, self.source)
                    .is_ok_and(|key| key.kind() == RowKind::Claim)
                {
                    (self.observe)();
                }
                visitor(key, value)
            })
    }

    fn visit_table_metadata(
        &self,
        visitor: &mut TableMetadataVisitor<'_>,
    ) -> Result<VisitOutcome, StoreError> {
        self.reader.visit_table_metadata(visitor)
    }

    fn visit_last(
        &self,
        table: TableName<'_>,
        visitor: &mut EntryVisitor<'_>,
    ) -> Result<VisitOutcome, StoreError> {
        self.reader.visit_last(table, visitor)
    }

    fn get(&self, table: TableName<'_>, key: &[u8]) -> Result<Option<Vec<u8>>, StoreError> {
        self.reader.get(table, key)
    }

    fn scan_from(
        &self,
        table: TableName<'_>,
        start: &[u8],
        limit: usize,
    ) -> Result<Vec<KeyValue>, StoreError> {
        self.reader.scan_from(table, start, limit)
    }

    fn scan_range(
        &self,
        table: TableName<'_>,
        start: &[u8],
        end: &[u8],
        limit: usize,
    ) -> Result<Vec<KeyValue>, StoreError> {
        self.reader.scan_range(table, start, end, limit)
    }

    fn last(&self, table: TableName<'_>) -> Result<Option<KeyValue>, StoreError> {
        self.reader.last(table)
    }

    fn inspect_table(&self, table: TableName<'_>) -> Result<TableInspection, StoreError> {
        self.reader.inspect_table(table)
    }
}

#[test]
fn consumed_claim_facts_do_not_remain_in_the_next_continuation() {
    let fixture = item_fixture();
    for writing in [false, true] {
        let reader: Box<dyn StoreRead> = if writing {
            Box::new(fixture.store.write().unwrap())
        } else {
            Box::new(fixture.store.read().unwrap())
        };
        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let sibling = memory.reserve(32).unwrap();
        let ControlFlow::Continue(mut measured) = measure_items(
            &*reader,
            &fixture.tables,
            EditionSourceKey::Location(&fixture.source),
            &memory,
            &mut || Ok(()),
        )
        .unwrap() else {
            panic!("unexpected stop")
        };
        let entered = Cell::new(0);
        let first = Cell::new(0);
        let observed = ClaimRangeObserver {
            reader: &*reader,
            source: fixture.source,
            observe: || {
                let active = memory.retained_bytes();
                if entered.replace(entered.get() + 1) == 0 {
                    first.set(active);
                } else {
                    // The first range owns a prefix until it hands off its
                    // continuation. Every later range owns only that key.
                    assert_eq!(
                        active + CLAIM_PREFIX_BYTES as u64 - first.get(),
                        size_of::<ReservedItemKey<'_, '_, ResourceBounds>>() as u64,
                    );
                }
            },
        };
        let mut checkpoints = 0;
        assert!(
            verify_claim_indexes(
                &observed,
                &fixture.tables,
                EditionSourceKey::Location(&fixture.source),
                &ClaimIndexSource::Full(&[]),
                &memory,
                &mut measured,
                &mut || {
                    checkpoints += 1;
                    Ok(())
                },
            )
            .unwrap()
            .is_continue()
        );
        assert_eq!(entered.get(), 7);
        assert!(
            checkpoints > entered.get(),
            "the original checkpoint also governs source replay"
        );
        drop(measured);
        assert_eq!(memory.retained_bytes(), 32);
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
    }
}

#[test]
fn a_refused_claim_continuation_precedes_replay() {
    use precision_resource_bounds::{ResourceBound, ResourceBoundError};

    let fixture = item_fixture();
    let claims = claim_fixtures::identity::identity_claims();
    let id = claims[0].0.id();
    let key = claim_item_key(fixture.source, id);
    let continuation = size_of::<ReservedItemKey<'_, '_, ResourceBounds>>();
    let attempted =
        (PreparedClaim::<'_, '_, ResourceBounds>::RECEIVING_BYTES + continuation) as u64;
    let bounds = ResourceBounds::builder()
        .pass_memory_bytes(attempted - 1)
        .build();
    let memory = ScopedMemory::new(&bounds);
    let result = PreparedClaim::read(
        EditionSourceKey::Location(&fixture.source),
        &key,
        Some(b"this source must remain unread"),
        ClaimModelRead::Checked {
            candidates: &[],
            stable_view: true,
        },
        &memory,
        &|| panic!("replay reached a refused continuation"),
    );
    assert!(matches!(
        result,
        Err(JournalError::Derived(DerivedError::Bound(ResourceBoundError::LimitReached {
            bound: ResourceBound::PassMemory, limit, attempted: reported,
        }))) if limit == attempted - 1 && reported == attempted
    ));
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn an_exact_claim_workspace_refusal_preserves_its_owner_only_scope() {
    use crate::derived::storage::UnverifiedFigure;

    struct Unread;

    impl SnapshotValues for Unread {
        fn visit_value_with_key(
            &self,
            _: TableName<'_>,
            _: &mut precision_store::SnapshotKeySource<'_>,
            _: &mut dyn FnMut(&[u8]),
        ) -> Result<(), StoreError> {
            panic!("the exact value must remain unread after the workspace refusal");
        }
    }

    let fixture = item_fixture();
    let claim = claim_fixtures::identity::identity_claims()[0].0.id();
    let key = claim_item_key(fixture.source, claim);
    let limit = (PreparedClaim::<'_, '_, ResourceBounds>::RECEIVING_BYTES
        + size_of::<ReservedItemKey<'_, '_, ResourceBounds>>()) as u64
        + 32;
    let bounds = ResourceBounds::builder().pass_memory_bytes(limit).build();
    let memory = ScopedMemory::new(&bounds);
    let sibling = memory.reserve(32).unwrap();
    let source = EditionSourceKey::Location(&fixture.source);
    let models = ClaimModelRead::Checked {
        candidates: &[],
        stable_view: true,
    };
    let ControlFlow::Continue(mut prepared) =
        PreparedClaim::read(source, &key, None, models, &memory, &|| {
            panic!("key selection must not validate the value")
        })
        .unwrap()
    else {
        panic!("key selection stopped");
    };
    let retained = memory.retained_bytes();
    assert!(
        prepared
            .read_exact_subject(
                (&Unread, fixture.tables.items().unwrap()),
                source,
                models,
                &mut || panic!("a refused workspace must not validate the value"),
            )
            .unwrap()
            .is_continue()
    );
    assert!(matches!(
        prepared.subject,
        PreparedClaimSubject::Unverified(NamespaceUnverified {
            namespace,
            operation: UnverifiedOperation::RowValidation,
            limit: reported_limit,
            figure: UnverifiedFigure::LowerBound(attempted),
        }) if namespace == fixture.source.namespace && reported_limit == limit && attempted > limit,
    ));
    assert_eq!(memory.retained_bytes(), retained);
    drop(prepared);
    assert_eq!(memory.retained_bytes(), 32);
    drop(sibling);
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn the_measured_claim_boundary_preserves_the_typed_scoped_refusal_and_sibling() {
    use crate::derived::storage::UnverifiedFigure;

    let fixture = item_fixture();
    let reader = fixture.store.read().unwrap();
    let admission = RecordingAdmission {
        bounds: ResourceBounds::default(),
        peak: Cell::new(0),
    };
    let memory = ScopedMemory::new(&admission);
    let sibling = memory.reserve(32).unwrap();
    let ControlFlow::Continue(mut measured) = measure_items(
        &reader,
        &fixture.tables,
        EditionSourceKey::Location(&fixture.source),
        &memory,
        &mut || Ok(()),
    )
    .unwrap() else {
        panic!("unexpected stop")
    };
    assert_eq!(
        verify_claim_indexes(
            &reader,
            &fixture.tables,
            EditionSourceKey::Location(&fixture.source),
            &ClaimIndexSource::Full(&[]),
            &memory,
            &mut measured,
            &mut || Ok(())
        )
        .unwrap(),
        ControlFlow::Continue(fixture.index_bytes)
    );
    let peak = admission.peak.get();
    drop(measured);
    drop(sibling);
    assert_eq!(memory.retained_bytes(), 0);
    for limit in [peak - 1, peak] {
        let admission = RecordingAdmission {
            bounds: ResourceBounds::builder().pass_memory_bytes(limit).build(),
            peak: Cell::new(0),
        };
        let memory = ScopedMemory::new(&admission);
        let sibling = memory.reserve(32).unwrap();
        let ControlFlow::Continue(mut measured) = measure_items(
            &reader,
            &fixture.tables,
            EditionSourceKey::Location(&fixture.source),
            &memory,
            &mut || Ok(()),
        )
        .unwrap() else {
            panic!("unexpected stop")
        };
        let ControlFlow::Continue(indexed) = verify_claim_indexes(
            &reader,
            &fixture.tables,
            EditionSourceKey::Location(&fixture.source),
            &ClaimIndexSource::Full(&[]),
            &memory,
            &mut measured,
            &mut || Ok(()),
        )
        .unwrap() else {
            panic!("unexpected stop")
        };
        if limit == peak {
            assert_eq!(indexed, fixture.index_bytes);
            assert_eq!(measured.unverified, None);
            assert!(measured.bytes_verified);
        } else {
            assert_eq!(
                measured.unverified,
                Some(NamespaceUnverified {
                    namespace: fixture.source.namespace,
                    operation: UnverifiedOperation::RowValidation,
                    limit,
                    figure: UnverifiedFigure::LowerBound(peak),
                })
            );
            assert!(!measured.bytes_verified);
            assert!(indexed < fixture.index_bytes);
        }
        drop(measured);
        assert_eq!(memory.retained_bytes(), 32);
        drop(sibling);
    }
}

#[test]
fn a_large_claim_requires_its_complete_element_index_when_source_validation_fits() {
    let claim = large_comment_claim();
    let value = encode_record(&claim).unwrap();
    assert!(value.len() > 16_384);
    for complete in [false, true] {
        let fixture = item_fixture();
        let (owner, element) =
            expected_keys(fixture.source, claim.id(), &claim.content().element());
        let mut writer = fixture.store.write().unwrap();
        writer
            .put(
                fixture.tables.items().unwrap(),
                &claim_item_key(fixture.source, claim.id()),
                &value,
            )
            .unwrap();
        writer
            .put(fixture.tables.owners().unwrap(), &owner, &[])
            .unwrap();
        if complete {
            writer
                .put(fixture.tables.elements().unwrap(), &element, &[])
                .unwrap();
        }
        writer.commit().unwrap();
        for writing in [false, true] {
            let reader: Box<dyn StoreRead> = if writing {
                Box::new(fixture.store.write().unwrap())
            } else {
                Box::new(fixture.store.read().unwrap())
            };
            let admission = RecordingAdmission {
                bounds: ResourceBounds::builder().pass_memory_bytes(16_384).build(),
                peak: Cell::new(0),
            };
            let memory = ScopedMemory::new(&admission);
            let sibling = memory.reserve(32).unwrap();
            let ControlFlow::Continue(mut measured) = measure_items(
                &*reader,
                &fixture.tables,
                EditionSourceKey::Location(&fixture.source),
                &memory,
                &mut || Ok(()),
            )
            .unwrap() else {
                panic!("unexpected stop")
            };
            assert!(
                validate_models(
                    &*reader,
                    &fixture.tables,
                    EditionSourceKey::Location(&fixture.source),
                    &[],
                    &memory,
                    &mut measured,
                    &mut || Ok(()),
                )
                .unwrap()
                .is_continue()
            );
            let indexed = verify_claim_indexes(
                &*reader,
                &fixture.tables,
                EditionSourceKey::Location(&fixture.source),
                &ClaimIndexSource::Full(&[]),
                &memory,
                &mut measured,
                &mut || Ok(()),
            );
            if complete {
                assert_eq!(
                    indexed.unwrap(),
                    ControlFlow::Continue(
                        fixture.index_bytes + (owner.len() + element.len()) as u64
                    )
                );
            } else {
                assert!(
                    matches!(indexed.unwrap_err(), JournalError::Derived(DerivedError::MissingIndexRow { namespace }) if namespace == fixture.source.namespace)
                );
            }
            assert!(measured.bytes_verified);
            assert_eq!(measured.unverified, None);
            eprintln!(
                "large_claim_bytes={} index_workspace_peak={} complete={complete} writer={writing}",
                value.len(),
                admission.peak.get()
            );
            drop(measured);
            assert_eq!(memory.retained_bytes(), 32);
            drop(sibling);
            assert_eq!(memory.retained_bytes(), 0);
        }
    }
}

#[test]
fn a_missing_owner_is_damage_after_a_large_claim_source_validates() {
    let fixture = item_fixture();
    let claim = large_comment_claim();
    let mut writer = fixture.store.write().unwrap();
    writer
        .put(
            fixture.tables.items().unwrap(),
            &claim_item_key(fixture.source, claim.id()),
            &encode_record(&claim).unwrap(),
        )
        .unwrap();
    writer.commit().unwrap();
    let reader = fixture.store.read().unwrap();
    let bounds = ResourceBounds::builder().pass_memory_bytes(4096).build();
    let memory = ScopedMemory::new(&bounds);
    let sibling = memory.reserve(32).unwrap();
    let mut checkpoint = || Ok(());
    let ControlFlow::Continue(mut measured) = measure_items(
        &reader,
        &fixture.tables,
        EditionSourceKey::Location(&fixture.source),
        &memory,
        &mut checkpoint,
    )
    .unwrap() else {
        panic!("unexpected stop")
    };
    let error = verify_claim_indexes(
        &reader,
        &fixture.tables,
        EditionSourceKey::Location(&fixture.source),
        &ClaimIndexSource::Full(&[]),
        &memory,
        &mut measured,
        &mut checkpoint,
    )
    .unwrap_err();
    assert!(
        matches!(error, JournalError::Derived(DerivedError::MissingIndexRow { namespace }) if namespace == fixture.source.namespace)
    );
    let item = claim_item_key(fixture.source, claim.id());
    let unavailable_span = usize::MAX..usize::MAX;
    let error = validate_stored_element_indexes(
        &reader,
        &fixture.tables,
        EditionSourceKey::Location(&fixture.source),
        claim.id().digest(),
        (&item, &unavailable_span),
        &memory,
    )
    .unwrap_err();
    assert!(
        matches!(error, JournalError::Derived(DerivedError::MissingIndexRow { namespace }) if namespace == fixture.source.namespace)
    );
    drop(measured);
    assert_eq!(memory.retained_bytes(), 32);
    drop(sibling);
}
