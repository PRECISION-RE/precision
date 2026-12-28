use std::cell::Cell;

use precision_resource_bounds::ScopedMemory;
use precision_resource_bounds::{ResourceBound, ResourceBoundError, ResourceBounds};
use precision_store::{Store, StoreRead, StoreWriter};

use super::*;
use crate::derived::storage::editions::item_measures::measure_items;
use crate::derived::storage::editions::tests::item_fixture::{item_fixture, large_comment_claim};
use crate::derived::tests::support::RecordingAdmission;

const WORKSPACE_BYTES: u64 = 16 * 1024;
const MODEL_ALLOWANCE_BYTES: u64 = 4 * 1024;
const SIBLING_BYTES: u64 = 32;
const LARGE_TRAILING_BYTES: usize = 64 * 1024;

#[test]
fn model_checkpoint_refusal_is_not_a_stored_row_refusal() {
    let fixture = item_fixture();
    let reader = fixture.store.read().unwrap();
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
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
    let calls = Cell::new(0);
    let refusal = validate_models(
        &reader,
        &fixture.tables,
        EditionSourceKey::Location(&fixture.source),
        &[],
        &memory,
        &mut measured,
        &mut || {
            calls.set(calls.get() + 1);
            if calls.get() == 2 {
                Err(JournalError::Derived(DerivedError::Bound(
                    ResourceBoundError::LimitReached {
                        bound: ResourceBound::PassMemory,
                        limit: 0,
                        attempted: 1,
                    },
                )))
            } else {
                Ok(())
            }
        },
    )
    .unwrap_err();
    assert!(matches!(
        refusal,
        JournalError::Derived(DerivedError::Bound(ResourceBoundError::LimitReached {
            bound: ResourceBound::PassMemory,
            limit: 0,
            attempted: 1,
        }))
    ));
    assert_eq!(
        calls.get(),
        2,
        "no later checkpoint follows the first model refusal"
    );
    assert!(measured.unverified.is_none());
}

#[test]
fn stored_item_models_fit_under_four_kibibytes() {
    let fixture = item_fixture();
    let reader = fixture.store.read().unwrap();
    let bounds = ResourceBounds::builder()
        .pass_memory_bytes(MODEL_ALLOWANCE_BYTES)
        .build();
    let memory = ScopedMemory::new(&bounds);
    let sibling = memory.reserve(SIBLING_BYTES).unwrap();
    let source = EditionSourceKey::Location(&fixture.source);
    let ControlFlow::Continue(mut measured) =
        measure_items(&reader, &fixture.tables, source, &memory, &mut || Ok(())).unwrap()
    else {
        panic!("unexpected census stop");
    };
    let ControlFlow::Continue(Some(_)) = validate_models(
        &reader,
        &fixture.tables,
        source,
        &[],
        &memory,
        &mut measured,
        &mut || Ok(()),
    )
    .unwrap() else {
        panic!("expected complete model validation under the original bound");
    };
    assert_eq!(measured.counts, fixture.counts);
    assert_eq!(measured.digest, fixture.digest);
    assert!(measured.unverified.is_none());
    drop(measured);
    assert_eq!(memory.retained_bytes(), SIBLING_BYTES);
    drop(sibling);
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn a_lowered_model_allowance_reports_unverified_rows_in_the_original_account() {
    use crate::derived::storage::{UnverifiedFigure, UnverifiedOperation};
    let fixture = item_fixture();
    let reader = fixture.store.read().unwrap();
    let bounds = ResourceBounds::builder()
        .pass_memory_bytes(MODEL_ALLOWANCE_BYTES)
        .build();
    let memory = ScopedMemory::new(&bounds);
    let sibling = memory.reserve(SIBLING_BYTES).unwrap();
    let source = EditionSourceKey::Location(&fixture.source);
    let ControlFlow::Continue(mut measured) =
        measure_items(&reader, &fixture.tables, source, &memory, &mut || Ok(())).unwrap()
    else {
        panic!("unexpected census stop");
    };
    // Measure a reached model checkpoint in the same passive account. Reserve
    // one byte beyond its remaining headroom without changing the owner or cap.
    let mut reached = memory.retained_bytes();
    let complete = validate_models(
        &reader,
        &fixture.tables,
        source,
        &[],
        &memory,
        &mut measured,
        &mut || {
            reached = reached.max(memory.retained_bytes());
            Ok(())
        },
    )
    .unwrap();
    assert!(matches!(complete, ControlFlow::Continue(Some(_))));
    let other_model_work_bytes = MODEL_ALLOWANCE_BYTES - reached + 1;
    let other_model_work = memory.reserve(other_model_work_bytes).unwrap();
    assert!(matches!(
        validate_models(
            &reader,
            &fixture.tables,
            source,
            &[],
            &memory,
            &mut measured,
            &mut || Ok(())
        )
        .unwrap(),
        ControlFlow::Continue(None)
    ));
    assert_eq!(measured.counts, fixture.counts);
    assert_eq!(measured.digest, fixture.digest);
    let outcome = measured
        .unverified
        .expect("unadmitted model validation cannot certify complete integrity");
    assert_eq!(outcome.namespace, fixture.source.namespace);
    assert_eq!(outcome.operation, UnverifiedOperation::RowValidation);
    assert_eq!(outcome.limit, MODEL_ALLOWANCE_BYTES);
    assert!(
        matches!(outcome.figure, UnverifiedFigure::LowerBound(attempted) if attempted > MODEL_ALLOWANCE_BYTES)
    );
    assert!(!measured.bytes_verified);
    drop(measured);
    assert_eq!(
        memory.retained_bytes(),
        SIBLING_BYTES + other_model_work_bytes
    );
    drop(other_model_work);
    assert_eq!(memory.retained_bytes(), SIBLING_BYTES);
    drop(sibling);
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn original_ordinal_bytes_keep_canonicality_and_lexical_causes_beyond_the_workspace() {
    use crate::derived::storage::editions::item_key::EditionItemKeyBytes;
    use precision_project_format::{SourceError, StoredRootError};
    let canonical = crate::derived::tests::support::ordinal_rows()
        .into_iter()
        .find(|(kind, _)| *kind == RowKind::ReturnRead)
        .unwrap()
        .1;
    let mut noncanonical = canonical.clone();
    noncanonical.resize(noncanonical.len() + LARGE_TRAILING_BYTES, b' ');
    for (bytes, valid, lexical) in [
        (canonical, true, false),
        (noncanonical, false, false),
        (b"zz".to_vec(), false, true),
    ] {
        let fixture = item_fixture();
        let key =
            EditionItemKeyBytes::new(fixture.source, RowKind::ReturnRead, &0_u64.to_be_bytes())
                .unwrap();
        let mut writer = fixture.store.write().unwrap();
        writer
            .put(fixture.tables.items().unwrap(), key.as_slice(), &bytes)
            .unwrap();
        writer.commit().unwrap();
        for writing in [false, true] {
            let reader: Box<dyn StoreRead> = if writing {
                Box::new(fixture.store.write().unwrap())
            } else {
                Box::new(fixture.store.read().unwrap())
            };
            let bounds = ResourceBounds::builder()
                .pass_memory_bytes(WORKSPACE_BYTES)
                .build();
            let memory = ScopedMemory::new(&bounds);
            let sibling = memory.reserve(SIBLING_BYTES).unwrap();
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
            let result = validate_models(
                &*reader,
                &fixture.tables,
                EditionSourceKey::Location(&fixture.source),
                &[],
                &memory,
                &mut measured,
                &mut || Ok(()),
            );
            if valid {
                assert!(result.unwrap().is_continue());
                assert_eq!(measured.digest, fixture.digest);
                assert!(measured.unverified.is_none());
            } else {
                assert_ne!(measured.digest, fixture.digest);
                let failure = result.unwrap_err();
                if lexical {
                    assert!(
                        matches!(
                            failure,
                            JournalError::Derived(DerivedError::StoredSource(
                                StoredRootError::Source {
                                    source: SourceError::Lexical { offset: 0, .. }
                                }
                            ))
                        ),
                        "{failure:?}"
                    );
                } else {
                    assert!(bytes.len() as u64 > WORKSPACE_BYTES);
                    assert!(
                        matches!(failure, JournalError::Derived(DerivedError::NonCanonical)),
                        "{failure:?}"
                    );
                }
            }
            drop(measured);
            assert_eq!(memory.retained_bytes(), SIBLING_BYTES);
            drop(sibling);
            assert_eq!(memory.retained_bytes(), 0);
        }
    }
}

#[test]
fn an_unknown_physical_item_kind_is_rejected_by_its_original_key_owner() {
    use crate::derived::storage::editions::item_key::EditionItemKeyError;
    use std::error::Error;
    const UNKNOWN_KIND: u8 = 0xee;
    let fixture = item_fixture();
    let mut key = fixture.source.key().to_vec();
    key.push(UNKNOWN_KIND);
    key.extend_from_slice(&0_u64.to_be_bytes());
    let mut writer = fixture.store.write().unwrap();
    writer
        .put(fixture.tables.items().unwrap(), &key, b"zz")
        .unwrap();
    writer.commit().unwrap();
    for writing in [false, true] {
        let reader: Box<dyn StoreRead> = if writing {
            Box::new(fixture.store.write().unwrap())
        } else {
            Box::new(fixture.store.read().unwrap())
        };
        let bounds = ResourceBounds::builder()
            .pass_memory_bytes(WORKSPACE_BYTES)
            .build();
        let memory = ScopedMemory::new(&bounds);
        let sibling = memory.reserve(SIBLING_BYTES).unwrap();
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
        assert_ne!(measured.digest, fixture.digest);
        let failure = validate_models(
            &*reader,
            &fixture.tables,
            EditionSourceKey::Location(&fixture.source),
            &[],
            &memory,
            &mut measured,
            &mut || Ok(()),
        )
        .unwrap_err();
        let mut cause: &(dyn Error + 'static) = &failure;
        loop {
            if let Some(EditionItemKeyError::Kind { tag }) =
                cause.downcast_ref::<EditionItemKeyError>()
            {
                assert_eq!(*tag, UNKNOWN_KIND);
                break;
            }
            cause = cause
                .source()
                .expect("the exact unknown-kind key failure remains walkable");
        }
        drop(measured);
        assert_eq!(memory.retained_bytes(), SIBLING_BYTES);
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
    }
}

#[test]
fn a_large_claim_keeps_its_original_identity_failure_before_index_validation() {
    use crate::derived::storage::editions::tests::index_fixture::claim_item_key;
    use precision_claims::{ClaimError, ClaimId};
    use precision_project_format::encode_record;
    use std::error::Error;

    let fixture = item_fixture();
    let claim = large_comment_claim();
    let declared = ClaimId::from_digest([0; 32]);
    assert_ne!(declared, claim.id());
    let mut value = serde_json::to_value(&claim).unwrap();
    value["id"] = serde_json::to_value(declared).unwrap();
    let value = encode_record(&value).unwrap();
    assert!(value.len() > 16_384);
    let mut writer = fixture.store.write().unwrap();
    writer
        .put(
            fixture.tables.items().unwrap(),
            &claim_item_key(fixture.source, claim.id()),
            &value,
        )
        .unwrap();
    writer.commit().unwrap();
    for writing in [false, true] {
        let reader: Box<dyn StoreRead> = if writing {
            Box::new(fixture.store.write().unwrap())
        } else {
            Box::new(fixture.store.read().unwrap())
        };
        let bounds = ResourceBounds::builder().pass_memory_bytes(16_384).build();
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
        let failure = validate_models(
            &*reader,
            &fixture.tables,
            EditionSourceKey::Location(&fixture.source),
            &[],
            &memory,
            &mut measured,
            &mut || Ok(()),
        )
        .unwrap_err();
        let mut cause: &(dyn Error + 'static) = &failure;
        loop {
            if let Some(ClaimError::IdMismatch {
                declared: actual,
                derived,
            }) = cause.downcast_ref::<ClaimError>()
            {
                assert_eq!(*actual, declared);
                assert_eq!(*derived, claim.id());
                break;
            }
            cause = cause
                .source()
                .expect("the original ClaimId mismatch remains walkable");
        }
        drop(measured);
        assert!(
            memory.retained_bytes() > 32,
            "the live identity failure retains its original cause"
        );
        drop(failure);
        assert_eq!(memory.retained_bytes(), 32);
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
    }
}

#[test]
fn all_six_original_item_kinds_keep_their_logical_digest_and_fixed_measures_on_readers_and_writers()
{
    let fixture = item_fixture();
    assert_eq!(fixture.counts.total(), 12);
    assert!(fixture.index_bytes > 0);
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
        let checkpoints = Cell::new(0);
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
        assert_eq!(measured.digest, fixture.digest);
        assert_eq!(measured.counts, fixture.counts);
        assert_eq!(measured.bytes, fixture.item_bytes);
        assert_eq!(measured.memory, fixture.memory);
        let measured_checkpoints = checkpoints.get();
        assert_eq!(measured_checkpoints, 1 + fixture.counts.total());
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
        assert!(
            checkpoints.get() > measured_checkpoints + fixture.counts.total(),
            "models must call the original checkpoint within source traversal",
        );
        assert_eq!(measured.unverified, None);
        assert!(measured.bytes_verified);
        assert_eq!(
            memory.retained_bytes(),
            32 + size_of::<ReservedItemMeasures<'_, '_, RecordingAdmission>>() as u64
        );
        eprintln!(
            "item_rows={} workspace_peak_bytes={} fixed_result_bytes={} writer={writing}",
            measured.counts.total(),
            admission.peak.get(),
            size_of::<ReservedItemMeasures<'_, '_, RecordingAdmission>>()
        );
        drop(measured);
        assert_eq!(memory.retained_bytes(), 32);
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
    }
}

#[test]
fn the_same_original_checkpoint_continues_after_measurement_and_refuses_before_model_access() {
    let fixture = item_fixture();
    let reader = fixture.store.read().unwrap();
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let sibling = memory.reserve(32).unwrap();
    let expected = ResourceBoundError::LimitReached {
        bound: ResourceBound::PassTimeBudget,
        limit: 7,
        attempted: 8,
    };
    let work = Cell::new(0);
    let refuse = Cell::new(false);
    let mut checkpoint = || {
        work.set(work.get() + 1);
        if refuse.get() {
            Err(DerivedError::Bound(expected).into())
        } else {
            Ok(())
        }
    };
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
    let measured_work = work.get();
    assert!(measured_work > 0);
    refuse.set(true);
    let error = validate_models(
        &reader,
        &fixture.tables,
        EditionSourceKey::Location(&fixture.source),
        &[],
        &memory,
        &mut measured,
        &mut checkpoint,
    )
    .unwrap_err();
    assert!(
        matches!(error, JournalError::Derived(DerivedError::Bound(actual)) if actual == expected)
    );
    assert_eq!(work.get(), measured_work + 1);
    drop(measured);
    assert_eq!(memory.retained_bytes(), 32);
    drop(sibling);
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn an_ordinal_gap_keeps_its_exact_source_key_cause_after_the_complete_digest_pass() {
    let fixture = item_fixture();
    let mut writer = fixture.store.write().unwrap();
    let mut reference = fixture.source.key().to_vec();
    reference.push(RowKind::Reference.tag());
    reference.extend_from_slice(&0_u64.to_be_bytes());
    let table = fixture.tables.items().unwrap();
    let value = writer.get(table, &reference).unwrap().unwrap();
    *reference.last_mut().unwrap() = 1;
    writer.put(table, &reference, &value).unwrap();

    let mut key = fixture.source.key().to_vec();
    key.push(4);
    key.extend_from_slice(&0_u64.to_be_bytes());
    let value = writer
        .get(fixture.tables.items().unwrap(), &key)
        .unwrap()
        .unwrap();
    writer
        .delete(fixture.tables.items().unwrap(), &key)
        .unwrap();
    let mut gap = fixture.source.key().to_vec();
    gap.push(4);
    gap.extend_from_slice(&1_u64.to_be_bytes());
    writer
        .put(fixture.tables.items().unwrap(), &gap, &value)
        .unwrap();
    writer.commit().unwrap();
    let reader = fixture.store.read().unwrap();
    let bounds = ResourceBounds::default();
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
    assert_ne!(measured.digest, fixture.digest);
    let error = validate_models(
        &reader,
        &fixture.tables,
        EditionSourceKey::Location(&fixture.source),
        &[],
        &memory,
        &mut measured,
        &mut checkpoint,
    )
    .unwrap_err();
    let mut cause: &(dyn std::error::Error + 'static) = &error;
    loop {
        if let Some(error) = cause.downcast_ref::<super::super::item_key::EditionItemKeyError>() {
            assert!(matches!(
                error,
                super::super::item_key::EditionItemKeyError::Ordinal {
                    kind: RowKind::ReturnRead,
                    expected: 0,
                    actual: 1
                }
            ));
            break;
        }
        cause = cause
            .source()
            .expect("the original ordinal cause remains walkable");
    }
    drop(measured);
    assert_eq!(memory.retained_bytes(), 32);
    drop(sibling);
    assert_eq!(memory.retained_bytes(), 0);
}
