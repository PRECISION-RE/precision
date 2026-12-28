use std::collections::BTreeMap;
use std::error::Error;
use std::ops::ControlFlow;

use precision_binary_model::{FileOffset, InputIdentity, StageAddress};
use precision_claims::Element;
use precision_project_format::{encode_identity, encode_record};
use precision_resource_bounds::ScopedMemory;
use precision_resource_bounds::{
    ResourceBound, ResourceBoundError, ResourceBounds, RunAttestation,
};
use precision_store::{KeyValue, Store, StoreRead, StoreWriter, TableName};
use precision_store_redb::RedbStore;

use super::*;
use crate::JournalError;
use crate::derived::storage::RowKind;
use crate::derived::storage::editions::control::NamespaceControl;
use crate::derived::storage::editions::index_key::EditionIndexKeyError;
use crate::derived::storage::editions::item_key::EditionItemKeyBytes;
use crate::derived::storage::editions::location::EditionLocation;
use crate::derived::storage::editions::production::NamespaceProduction;
use crate::derived::storage::editions::staging::ImmutableStageError;
use crate::derived::storage::editions::staging::record_id::ImmutableRecordId;
use crate::derived::storage::editions::tests::index_fixture::expected_keys;
use crate::derived::storage::editions::tests::item_fixture::all_kinds_candidate;
use crate::derived::storage::editions::tests::raw_tables::snapshot;
use crate::derived::storage::namespace_rows::namespace_parts;
use crate::derived::tests::support::RecordingAdmission;
use crate::derived::{DerivedNamespace, DerivedRecipe, FamilyTables, NamespaceState};
use crate::schema::{FamilyGeneration, FamilyRole};

const AUXILIARY: TableName<'static> = precision_store::table_name!("staging-proof-auxiliary");

mod row_encodings;

fn open() -> (tempfile::TempDir, RedbStore, FamilyTables) {
    let directory = tempfile::tempdir().unwrap();
    let store = RedbStore::open(&directory.path().join("immutable-staging.redb")).unwrap();
    let mut writer = store.write().unwrap();
    writer
        .put(AUXILIARY, b"preserve", b"original unrelated bytes")
        .unwrap();
    writer.commit().unwrap();
    (directory, store, FamilyTables::of(FamilyGeneration::FIRST))
}

fn add_expected(
    rows: &mut BTreeMap<String, Vec<KeyValue>>,
    table: TableName<'_>,
    key: Vec<u8>,
    value: Vec<u8>,
) {
    rows.entry(table.as_str().to_owned())
        .or_default()
        .push(KeyValue::new(key, value));
}

fn original_stop(limit: u64, attempted: u64) -> JournalError {
    JournalError::ResourceAdmission(ResourceBoundError::LimitReached {
        bound: ResourceBound::PassTimeBudget,
        limit,
        attempted,
    })
}

fn row_count(tables: &BTreeMap<String, Vec<KeyValue>>) -> u64 {
    tables.values().map(Vec::len).sum::<usize>() as u64
}

/// Production record of `candidate`, and `stored` with every row its staging writes under `source`.
///
/// The rows are built without the staging code.
fn expected_production<'candidate>(
    candidate: &'candidate DerivedNamespace,
    attestation: &RunAttestation,
    tables: &FamilyTables,
    source: EditionLocation,
    stored: BTreeMap<String, Vec<KeyValue>>,
) -> (
    NamespaceProduction<&'candidate DerivedRecipe>,
    BTreeMap<String, Vec<KeyValue>>,
) {
    let (header, logical_rows) = namespace_parts(source.namespace, candidate).unwrap();
    let encoded_attestation = encode_identity(attestation).unwrap();
    let items = || {
        logical_rows
            .iter()
            .filter(|row| row.role() == FamilyRole::Items)
    };
    let production = NamespaceProduction {
        namespace: source.namespace,
        recipe: &candidate.recipe,
        read_revision: candidate.read_revision,
        mapping: candidate.qualification.as_ref().map(|value| value.mapping),
        evidence: candidate.evidence,
        bytes: logical_rows
            .iter()
            .filter(|row| row.role() != FamilyRole::Namespaces)
            .map(|row| (row.key().len() + row.value().len() + 32) as u64)
            .sum(),
        memory: items().map(|row| row.value().len() as u64).sum(),
        counts: header.counts,
        content_digest: header.content_digest,
        producing_attestation: Some(InputIdentity::of_content(&encoded_attestation)),
    };
    let mut rows = stored;
    for row in items() {
        let mut key = source.key().to_vec();
        key.extend_from_slice(&row.key()[32..]);
        add_expected(
            &mut rows,
            tables.items().unwrap(),
            key,
            row.value().to_vec(),
        );
    }
    for claim in &candidate.claims {
        let (owner, element) = expected_keys(source, claim.id(), &claim.content().element());
        add_expected(&mut rows, tables.owners().unwrap(), owner, Vec::new());
        add_expected(&mut rows, tables.elements().unwrap(), element, Vec::new());
    }
    let envelope = encode_record(&production).unwrap();
    add_expected(
        &mut rows,
        tables.namespaces().unwrap(),
        source.key().to_vec(),
        envelope,
    );
    add_expected(
        &mut rows,
        tables.attestations().unwrap(),
        source.key().to_vec(),
        encoded_attestation,
    );
    for table in rows.values_mut() {
        table.sort();
    }
    (production, rows)
}

fn recording_admission(workspace_limit: u64) -> RecordingAdmission {
    RecordingAdmission {
        bounds: ResourceBounds::builder()
            .pass_memory_bytes(workspace_limit)
            .build(),
        peak: std::cell::Cell::new(0),
    }
}

#[test]
fn all_actual_items_indexes_attestation_and_envelope_match_independent_bytes_and_repeat_unchanged()
{
    let (_directory, store, tables) = open();
    let candidate = all_kinds_candidate();
    let namespace = candidate.recipe.namespace().unwrap();
    let attestation = consumed(ResourceBound::PassTimeBudget, 1234);
    let workspace_limit = 16 * 1024;
    let admission = recording_admission(workspace_limit);
    let memory = ScopedMemory::new(&admission);
    let sibling = memory.reserve(32).unwrap();
    let ControlFlow::Continue(prepared) = PreparedNamespace::prepare(
        namespace,
        &candidate,
        Some(&attestation),
        &memory,
        &mut || Ok(()),
    )
    .unwrap() else {
        panic!("unexpected stop")
    };
    let source = *prepared.location();
    let stored = snapshot(&store.read().unwrap());
    let stored_count = row_count(&stored);
    let (expected, mut expected_rows) =
        expected_production(&candidate, &attestation, &tables, source, stored);
    assert_eq!(source.edition, expected.identity_in(&memory).unwrap());
    let expected_envelope = encode_record(&expected).unwrap();
    let expected_attestation = encode_identity(&attestation).unwrap();
    let mut calls = 0;
    let ControlFlow::Continue(staged) = prepared
        .stage(store.write().unwrap(), &tables, &mut || {
            calls += 1;
            Ok(())
        })
        .unwrap()
    else {
        panic!("unexpected stop")
    };
    assert_eq!(snapshot(staged.writer()), expected_rows);
    assert_eq!(
        staged.writes().written,
        row_count(&expected_rows) - stored_count
    );
    assert_eq!(
        staged.writes().added,
        expected.bytes
            + 64
            + expected_envelope.len() as u64
            + 64
            + expected_attestation.len() as u64
    );
    assert_eq!(staged.writes().deleted, 0);
    assert_eq!(staged.writes().removed, 0);
    let control = NamespaceControl {
        observed: source.edition,
        confirmed: Some(source.edition),
        state: NamespaceState::Current,
    };
    let control_bytes = encode_record(&control).unwrap();
    add_expected(
        &mut expected_rows,
        tables.namespaces().unwrap(),
        namespace.identity().digest().to_vec(),
        control_bytes.clone(),
    );
    for table in expected_rows.values_mut() {
        table.sort();
    }
    staged
        .commit_with(|writer, prepared| {
            assert_eq!(*prepared.location(), source);
            writer.put(
                tables.namespaces()?,
                namespace.identity().digest(),
                &control_bytes,
            )?;
            Ok::<_, JournalError>(())
        })
        .unwrap();
    assert_eq!(snapshot(&store.read().unwrap()), expected_rows);
    assert_eq!(memory.retained_bytes(), 32);
    assert_repeat_is_empty(
        &store,
        &tables,
        namespace,
        &candidate,
        &attestation,
        &memory,
    );
    assert_eq!(snapshot(&store.read().unwrap()), expected_rows);
    assert_eq!(memory.retained_bytes(), 32);
    drop(sibling);
    assert_eq!(memory.retained_bytes(), 0);
    assert!(admission.peak.get() <= workspace_limit);
    eprintln!(
        "complete_stage_checkpoint_calls={calls} original_workspace_peak={}",
        admission.peak.get()
    );
}

fn assert_repeat_is_empty(
    store: &RedbStore,
    tables: &FamilyTables,
    namespace: precision_claims::NamespaceId,
    candidate: &DerivedNamespace,
    attestation: &RunAttestation,
    memory: &ScopedMemory<'_, RecordingAdmission>,
) {
    let repeated =
        PreparedNamespace::prepare(namespace, candidate, Some(attestation), memory, &mut || {
            Ok(())
        })
        .unwrap()
        .continue_value()
        .expect("unexpected stop")
        .stage(store.write().unwrap(), tables, &mut || Ok(()))
        .unwrap()
        .continue_value()
        .expect("unexpected stop");
    assert_eq!(repeated.writes().written, 0);
    assert_eq!(repeated.writes().added, 0);
    repeated
        .commit_with(|_, _| Ok::<_, JournalError>(()))
        .unwrap();
}

#[test]
fn a_late_immutable_item_conflict_abandons_every_earlier_staged_row() {
    let (_directory, store, tables) = open();
    let candidate = all_kinds_candidate();
    let namespace = candidate.recipe.namespace().unwrap();
    let attestation = RunAttestation::default();
    let bounds = ResourceBounds::builder().pass_memory_bytes(32_768).build();
    let memory = ScopedMemory::new(&bounds);
    let sibling = memory.reserve(32).unwrap();
    let ControlFlow::Continue(prepared) = PreparedNamespace::prepare(
        namespace,
        &candidate,
        Some(&attestation),
        &memory,
        &mut || Ok(()),
    )
    .unwrap() else {
        panic!("unexpected stop")
    };
    let location = *prepared.location();
    let key = EditionItemKeyBytes::new(location, RowKind::Refusal, &0_u64.to_be_bytes()).unwrap();
    let mut prior = store.write().unwrap();
    prior
        .put(
            tables.items().unwrap(),
            key.as_slice(),
            b"original immutable conflict bytes",
        )
        .unwrap();
    prior.commit().unwrap();
    let before = snapshot(&store.read().unwrap());
    let refused = prepared
        .stage(store.write().unwrap(), &tables, &mut || Ok(()))
        .unwrap_err();
    assert!(matches!(refused, ImmutableStageError::Conflict {
        location: actual, generation, record: ImmutableRecordId::Ordinal { kind: RowKind::Refusal, ordinal: 0 }
    } if *actual == location && generation == tables.generation()));
    assert_eq!(snapshot(&store.read().unwrap()), before);
    assert_eq!(memory.retained_bytes(), 32);
    drop(sibling);
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn original_early_middle_and_post_validation_stops_leave_no_committable_partial_writer() {
    let (_directory, store, tables) = open();
    let candidate = all_kinds_candidate();
    let namespace = candidate.recipe.namespace().unwrap();
    let attestation = RunAttestation::default();
    let bounds = ResourceBounds::builder().pass_memory_bytes(32_768).build();
    let memory = ScopedMemory::new(&bounds);
    let sibling = memory.reserve(32).unwrap();
    let before = snapshot(&store.read().unwrap());
    let mut total = 0;
    let staged = PreparedNamespace::prepare(
        namespace,
        &candidate,
        Some(&attestation),
        &memory,
        &mut || Ok(()),
    )
    .unwrap()
    .continue_value()
    .expect("unexpected stop")
    .stage(store.write().unwrap(), &tables, &mut || {
        total += 1;
        Ok(())
    })
    .unwrap()
    .continue_value()
    .expect("unexpected stop");
    drop(staged);
    assert_eq!(snapshot(&store.read().unwrap()), before);
    for stop_at in [1, total / 2, total] {
        let mut calls = 0;
        let ControlFlow::Continue(prepared) = PreparedNamespace::prepare(
            namespace,
            &candidate,
            Some(&attestation),
            &memory,
            &mut || Ok(()),
        )
        .unwrap() else {
            panic!("unexpected stop")
        };
        let refused = prepared
            .stage(store.write().unwrap(), &tables, &mut || {
                calls += 1;
                if calls == stop_at {
                    Err(original_stop(stop_at - 1, stop_at))
                } else {
                    Ok(())
                }
            })
            .unwrap_err();
        assert_eq!(calls, stop_at);
        assert!(
            matches!(refused, ImmutableStageError::Source(JournalError::ResourceAdmission(ResourceBoundError::LimitReached {
            bound: ResourceBound::PassTimeBudget, limit, attempted,
        })) if limit == stop_at - 1 && attempted == stop_at)
        );
        assert_eq!(snapshot(&store.read().unwrap()), before);
        assert_eq!(memory.retained_bytes(), 32);
    }
    drop(sibling);
    assert_eq!(memory.retained_bytes(), 0);
    eprintln!("complete_stage_last_checkpoint={total}");
}

#[test]
fn a_completion_refusal_rolls_back_source_rows_and_the_new_control_together() {
    let (_directory, store, tables) = open();
    let candidate = all_kinds_candidate();
    let namespace = candidate.recipe.namespace().unwrap();
    let attestation = RunAttestation::default();
    let bounds = ResourceBounds::builder().pass_memory_bytes(32_768).build();
    let memory = ScopedMemory::new(&bounds);
    let before = snapshot(&store.read().unwrap());
    let staged = PreparedNamespace::prepare(
        namespace,
        &candidate,
        Some(&attestation),
        &memory,
        &mut || Ok(()),
    )
    .unwrap()
    .continue_value()
    .expect("unexpected stop")
    .stage(store.write().unwrap(), &tables, &mut || Ok(()))
    .unwrap()
    .continue_value()
    .expect("unexpected stop");
    let refused = staged
        .commit_with(|writer, prepared| {
            let control = NamespaceControl {
                observed: prepared.location().edition,
                confirmed: None,
                state: NamespaceState::Current,
            };
            writer.put(
                tables.namespaces()?,
                namespace.identity().digest(),
                &encode_record(&control).unwrap(),
            )?;
            Err::<(), _>(original_stop(0, 1))
        })
        .unwrap_err();
    assert!(matches!(
        refused,
        StagedCommitError::Completion(JournalError::ResourceAdmission(
            ResourceBoundError::LimitReached {
                bound: ResourceBound::PassTimeBudget,
                limit: 0,
                attempted: 1,
            }
        ))
    ));
    assert_eq!(snapshot(&store.read().unwrap()), before);
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn an_extra_wrong_element_reverse_index_is_refused_even_beside_the_complete_correct_forward_indexes()
 {
    let (_directory, store, tables) = open();
    let candidate = all_kinds_candidate();
    let namespace = candidate.recipe.namespace().unwrap();
    let attestation = RunAttestation::default();
    let bounds = ResourceBounds::builder().pass_memory_bytes(32_768).build();
    let memory = ScopedMemory::new(&bounds);
    let ControlFlow::Continue(prepared) = PreparedNamespace::prepare(
        namespace,
        &candidate,
        Some(&attestation),
        &memory,
        &mut || Ok(()),
    )
    .unwrap() else {
        panic!("unexpected stop")
    };
    let wrong_element = Element::new(
        InputIdentity::of_content(b"wrong index input"),
        StageAddress::FileImage(FileOffset::new(999)),
    );
    assert_ne!(wrong_element, candidate.claims[0].content().element());
    let (_, wrong_key) = expected_keys(
        *prepared.location(),
        candidate.claims[0].id(),
        &wrong_element,
    );
    let mut prior = store.write().unwrap();
    prior
        .put(tables.elements().unwrap(), &wrong_key, &[])
        .unwrap();
    prior.commit().unwrap();
    let before = snapshot(&store.read().unwrap());
    let refused = prepared
        .stage(store.write().unwrap(), &tables, &mut || Ok(()))
        .unwrap_err();
    let mut cause: Option<&(dyn Error + 'static)> = Some(&refused);
    let mut exact_element_cause = false;
    while let Some(current) = cause {
        exact_element_cause |= matches!(
            current.downcast_ref::<EditionIndexKeyError>(),
            Some(EditionIndexKeyError::Element)
        );
        cause = current.source();
    }
    assert!(exact_element_cause, "{refused:?}");
    assert_eq!(snapshot(&store.read().unwrap()), before);
    assert_eq!(memory.retained_bytes(), 0);
}

fn consumed(bound: ResourceBound, limit: u64) -> RunAttestation {
    let encoded_bound = serde_json::to_value(bound).unwrap();
    serde_json::from_value(
        serde_json::json!({ (encoded_bound.as_str().unwrap()): limit.to_string() }),
    )
    .unwrap()
}

#[test]
fn a_large_item_refuses_small_original_staging_memory_and_succeeds_with_the_raised_allowance() {
    let (_directory, store, tables) = open();
    let mut candidate = all_kinds_candidate();
    candidate.claims =
        vec![crate::derived::storage::editions::tests::item_fixture::large_comment_claim()];
    let record_bytes = encode_record(&candidate.claims[0]).unwrap();
    assert!(record_bytes.len() > 4096);
    let namespace = candidate.recipe.namespace().unwrap();
    let attestation = RunAttestation::default();
    let before = snapshot(&store.read().unwrap());
    for limit in [4096, 131_072] {
        let bounds = ResourceBounds::builder().pass_memory_bytes(limit).build();
        let memory = ScopedMemory::new(&bounds);
        let sibling = memory.reserve(32).unwrap();
        let ControlFlow::Continue(prepared) = PreparedNamespace::prepare(
            namespace,
            &candidate,
            Some(&attestation),
            &memory,
            &mut || Ok(()),
        )
        .unwrap() else {
            panic!("unexpected stop")
        };
        let location = *prepared.location();
        let outcome = prepared.stage(store.write().unwrap(), &tables, &mut || Ok(()));
        if limit == 4096 {
            let refused = outcome.unwrap_err();
            assert!(
                matches!(refused, ImmutableStageError::Source(JournalError::Derived(crate::DerivedError::Bound(
                ResourceBoundError::LimitReached { bound: ResourceBound::PassMemory, limit: 4096, attempted }
            ))) if attempted > record_bytes.len() as u64)
            );
            assert_eq!(snapshot(&store.read().unwrap()), before);
        } else {
            let ControlFlow::Continue(staged) = outcome.unwrap() else {
                panic!("unexpected stop")
            };
            let key = EditionItemKeyBytes::new(
                location,
                RowKind::Claim,
                candidate.claims[0].id().digest(),
            )
            .unwrap();
            assert_eq!(
                staged
                    .writer()
                    .get(tables.items().unwrap(), key.as_slice())
                    .unwrap(),
                Some(encode_record(&candidate.claims[0]).unwrap())
            );
            staged
                .commit_with(|writer, prepared| {
                    let control = NamespaceControl {
                        observed: prepared.location().edition,
                        confirmed: Some(prepared.location().edition),
                        state: NamespaceState::Current,
                    };
                    writer.put(
                        tables.namespaces()?,
                        namespace.identity().digest(),
                        &encode_record(&control).unwrap(),
                    )?;
                    Ok::<_, JournalError>(())
                })
                .unwrap();
            assert_ne!(snapshot(&store.read().unwrap()), before);
        }
        assert_eq!(memory.retained_bytes(), 32);
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
    }
}

#[test]
fn an_empty_unaccepted_source_keeps_attestation_absent_and_refuses_an_existing_orphan() {
    for orphan in [false, true] {
        let (_directory, store, tables) = open();
        let mut candidate = all_kinds_candidate();
        candidate.claims.clear();
        candidate.reads = precision_claims::ReadCertificate::new(Vec::new());
        candidate.qualification = None;
        candidate.evidence = None;
        candidate.read_revision = None;
        candidate.state = NamespaceState::Pending {
            cause: crate::PendingCause::MissingOutput,
        };
        let namespace = candidate.recipe.namespace().unwrap();
        let bounds = ResourceBounds::builder().pass_memory_bytes(32_768).build();
        let memory = ScopedMemory::new(&bounds);
        let ControlFlow::Continue(prepared) =
            PreparedNamespace::prepare(namespace, &candidate, None, &memory, &mut || Ok(()))
                .unwrap()
        else {
            panic!("unexpected stop")
        };
        let location = *prepared.location();
        if orphan {
            let mut prior = store.write().unwrap();
            prior
                .put(
                    tables.attestations().unwrap(),
                    &location.key(),
                    b"original orphan attestation",
                )
                .unwrap();
            prior.commit().unwrap();
        }
        let before = snapshot(&store.read().unwrap());
        let staged = prepared.stage(store.write().unwrap(), &tables, &mut || Ok(()));
        if orphan {
            assert!(
                matches!(staged.unwrap_err(), ImmutableStageError::UnexpectedAttestation { location: actual, generation }
                if actual == location && generation == tables.generation())
            );
            assert_eq!(snapshot(&store.read().unwrap()), before);
        } else {
            let ControlFlow::Continue(staged) = staged.unwrap() else {
                panic!("unexpected stop")
            };
            assert_eq!(staged.writes().written, 1);
            staged
                .commit_with(|writer, prepared| {
                    let control = NamespaceControl {
                        observed: prepared.location().edition,
                        confirmed: None,
                        state: candidate.state.clone(),
                    };
                    writer.put(
                        tables.namespaces()?,
                        namespace.identity().digest(),
                        &encode_record(&control).unwrap(),
                    )?;
                    Ok::<_, JournalError>(())
                })
                .unwrap();
            let actual = snapshot(&store.read().unwrap());
            assert!(!actual.contains_key(tables.attestations().unwrap().as_str()));
            assert_eq!(actual[tables.namespaces().unwrap().as_str()].len(), 2);
        }
        assert_eq!(memory.retained_bytes(), 0);
    }
}

#[test]
fn namespace_presence_and_actual_attestation_membership_refuse_before_any_source_effect() {
    let (_directory, store, _tables) = open();
    let mut candidate = all_kinds_candidate();
    let namespace = candidate.recipe.namespace().unwrap();
    let attestation = RunAttestation::default();
    let bounds = ResourceBounds::builder().pass_memory_bytes(32_768).build();
    let memory = ScopedMemory::new(&bounds);
    let before = snapshot(&store.read().unwrap());
    let wrong =
        precision_claims::NamespaceId::new(InputIdentity::of_content(b"wrong candidate namespace"));
    let refused =
        PreparedNamespace::prepare(wrong, &candidate, Some(&attestation), &memory, &mut || {
            Ok(())
        })
        .unwrap_err();
    assert!(
        matches!(refused, NamespacePreparationError::Namespace { expected, actual } if expected == namespace && actual == wrong)
    );
    let refused = PreparedNamespace::prepare(namespace, &candidate, None, &memory, &mut || Ok(()))
        .unwrap_err();
    let mut cause: Option<&(dyn Error + 'static)> = Some(&refused);
    let mut missing = false;
    while let Some(current) = cause {
        missing |= matches!(current.downcast_ref::<crate::derived::storage::editions::production::ProductionBindingError>(),
            Some(crate::derived::storage::editions::production::ProductionBindingError::MissingAttestation { namespace: actual }) if *actual == namespace);
        cause = current.source();
    }
    assert!(missing, "{refused:?}");
    let overlap = consumed(ResourceBound::PassMemory, 32_768);
    candidate.recipe.bounds =
        serde_json::from_value(serde_json::to_value(&overlap).unwrap()).unwrap();
    let namespace = candidate.recipe.namespace().unwrap();
    let refused =
        PreparedNamespace::prepare(namespace, &candidate, Some(&overlap), &memory, &mut || {
            Ok(())
        })
        .unwrap_err();
    let mut cause: Option<&(dyn Error + 'static)> = Some(&refused);
    let mut exact_overlap = false;
    while let Some(current) = cause {
        exact_overlap |= matches!(current.downcast_ref::<crate::derived::DerivedAttestationError>(),
            Some(crate::derived::DerivedAttestationError::IdentityOverlap { namespace: actual, bound: ResourceBound::PassMemory }) if *actual == namespace);
        cause = current.source();
    }
    assert!(exact_overlap, "{refused:?}");
    assert_eq!(snapshot(&store.read().unwrap()), before);
    assert_eq!(memory.retained_bytes(), 0);
}
