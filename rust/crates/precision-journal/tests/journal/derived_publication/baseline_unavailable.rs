//! A namespace whose history left the active catalogue has no trusted confirmed baseline: its next publication is
//! retained as a candidate outside current support and is never taken for the baseline.

use precision_claims::NamespaceId;
use precision_journal::{
    AppendOutcome, AppendRequest, DerivedError, FamilyGeneration, Journal, JournalError,
    NamespaceState, PendingCause, PublicationOutcome, RecoveryConfirmation,
};
use precision_resource_bounds::ResourceBounds;
use precision_store::{Store, StoreRead, StoreWriter, TableName};
use precision_store_redb::RedbStore;

use super::support::{
    call_then_memory_code, call_then_memory_code_with_operand, publish_fixture_outcome,
    publish_unselected, select_request,
};
use crate::common::{Project, person, status_evidence};

const STATE: &str = "state";

fn other_code() -> Vec<u8> {
    call_then_memory_code_with_operand(0x2c)
}

fn publish_baseline_candidate(journal: &Journal<RedbStore>, code: &[u8]) -> NamespaceId {
    let fixture = crate::common::native_publication::native_fixture(code);
    let (namespace, _, outcome) = publish_fixture_outcome(journal, fixture);
    assert!(
        matches!(outcome, PublicationOutcome::Excluded { .. }),
        "{outcome:?}"
    );
    namespace
}

fn loss_key(namespace: NamespaceId) -> Vec<u8> {
    [
        b"baseline-unavailable/".as_slice(),
        namespace.identity().digest().as_slice(),
    ]
    .concat()
}

fn summary_of(
    journal: &Journal<RedbStore>,
    namespace: NamespaceId,
) -> precision_journal::NamespaceSummary {
    status_evidence(journal)
        .namespaces
        .remove(&namespace)
        .expect("the namespace is listed")
}

#[test]
fn a_namespace_never_withdrawn_is_published_as_current_support() {
    let project = Project::new();
    let (namespace, _) = publish_unselected(&project.journal, &call_then_memory_code());
    assert_eq!(
        summary_of(&project.journal, namespace).state,
        NamespaceState::Current
    );
}

#[test]
fn a_republished_withdrawn_namespace_is_a_candidate_bound_to_its_content_and_not_a_baseline() {
    let project = Project::new();
    let journal = &project.journal;
    let (withdrawn, _) = publish_unselected(journal, &call_then_memory_code());
    journal
        .advance_family_generation(
            journal
                .analysis_summary()
                .unwrap()
                .continue_value()
                .expect("summary must complete")
                .revision,
            &[FamilyGeneration::FIRST],
        )
        .unwrap()
        .continue_value()
        .expect("generation advance must complete");
    let (untouched, _) = publish_unselected(journal, &other_code());
    assert_eq!(
        summary_of(journal, untouched).state,
        NamespaceState::Current,
        "a namespace that kept its baseline is current"
    );
    let again = publish_baseline_candidate(journal, &call_then_memory_code());
    assert_eq!(again, withdrawn, "the same output is the same namespace");
    let summary = summary_of(journal, withdrawn);
    assert!(
        matches!(
            &summary.state,
            NamespaceState::Pending {
                cause: PendingCause::BaselineUnavailable { candidate, .. }
            } if *candidate == summary.content_digest
        ),
        "the output is pending behind its own content digest: {:?}",
        summary.state
    );
    let revision = journal
        .analysis_summary()
        .unwrap()
        .continue_value()
        .expect("summary must complete")
        .revision;
    #[cfg(feature = "test-support")]
    let tables = journal
        .with_store_read_for_tests(precision_fixtures::read_table_rows)
        .unwrap();
    let outcome = publish_again(journal);
    assert_eq!(
        summary_of(journal, withdrawn),
        summary,
        "equal rerun must preserve the complete namespace summary"
    );
    assert_eq!(outcome, PublicationOutcome::Unchanged { revision });
    #[cfg(feature = "test-support")]
    assert_eq!(
        journal
            .with_store_read_for_tests(precision_fixtures::read_table_rows)
            .unwrap(),
        tables
    );
    assert_eq!(summary_of(journal, withdrawn).state, summary.state);
}

/// Publishes the withdrawn namespace's fixture once more and returns the outcome.
fn publish_again(journal: &Journal<RedbStore>) -> PublicationOutcome {
    let fixture = crate::common::native_publication::native_fixture(&call_then_memory_code());
    let capability = journal
        .register_native_producer(fixture.recipe.clone())
        .unwrap();
    let snapshot = journal
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot must complete");
    let reads = fixture
        .certificate(
            &snapshot,
            &super::support::native_selectors(&fixture.qualification),
        )
        .unwrap();
    let prior_reads = snapshot
        .namespace_reads(fixture.recipe.namespace().unwrap())
        .unwrap()
        .continue_value()
        .expect("read certificate must complete")
        .unwrap();
    assert_eq!(
        reads.observations(),
        prior_reads.observations(),
        "equal reruns require equal reads"
    );
    let stored =
        status_evidence(journal).attestations()[&fixture.recipe.namespace().unwrap()].clone();
    assert_eq!(
        fixture.run.attestation().unwrap(),
        stored,
        "equal reruns require equal producing attestations"
    );
    let outcome = journal
        .publish_namespace_fixture(
            &capability,
            snapshot.revision(),
            fixture.claims,
            reads,
            fixture.qualification,
            &precision_journal::PublicationResources::builder()
                .producer(&fixture.run)
                .build(),
        )
        .unwrap()
        .continue_value()
        .expect("publication must complete");
    assert_eq!(
        fixture.run.attestation().unwrap(),
        stored,
        "equal reruns require equal completed producing attestations"
    );
    outcome
}

#[test]
fn the_loss_survives_a_reopen_and_its_bytes_are_accounted() {
    let project = Project::new();
    let (withdrawn, _) = publish_unselected(&project.journal, &call_then_memory_code());
    project
        .journal
        .advance_family_generation(
            project
                .journal
                .analysis_summary()
                .unwrap()
                .continue_value()
                .expect("summary must complete")
                .revision,
            &[FamilyGeneration::FIRST],
        )
        .unwrap()
        .continue_value()
        .expect("generation advance must complete");
    let (project, record) = project.read_closed(|store| {
        store
            .read()
            .unwrap()
            .get(TableName::new(STATE).unwrap(), &loss_key(withdrawn))
            .unwrap()
    });
    assert_eq!(
        record,
        Some([[1, 1].as_slice(), &1u64.to_be_bytes()].concat()),
        "the record names the sealed family that held the namespace"
    );
    publish_baseline_candidate(&project.journal, &call_then_memory_code());
    let project = project.reopened();
    assert!(
        matches!(
            summary_of(&project.journal, withdrawn).state,
            NamespaceState::Pending {
                cause: PendingCause::BaselineUnavailable { .. }
            }
        ),
        "the reopened catalogue still holds the candidate pending"
    );
}

#[test]
fn a_loss_record_that_does_not_decode_is_refused_with_the_store_unchanged() {
    let project = Project::new();
    let (namespace, _) = publish_unselected(&project.journal, &call_then_memory_code());
    let Project { directory, journal } = project;
    drop(journal);
    let store = RedbStore::open(&Project::store_path(&directory)).unwrap();
    let mut writer = store.write().unwrap();
    writer
        .put(
            TableName::new(STATE).unwrap(),
            &loss_key(namespace),
            &[9, 9],
        )
        .unwrap();
    writer.commit().unwrap();
    drop(store);
    let store = RedbStore::open(&Project::store_path(&directory)).unwrap();
    let refused = crate::common::open_journal(store, directory.path(), ResourceBounds::default())
        .unwrap_err();
    assert!(
        matches!(refused, JournalError::BaselineLossRefused { .. }),
        "{refused:?}"
    );
}

/// A selected namespace published, withdrawn with its family and published again: it holds a candidate without a
/// baseline. Returns it with the candidate digest and the evidence address the confirmation must name.
fn selected_candidate(
    project: &Project,
) -> (
    NamespaceId,
    precision_binary_model::InputIdentity,
    precision_claims::EvidenceAddress,
) {
    let journal = &project.journal;
    let code = call_then_memory_code();
    let recipe = crate::common::native_publication::native_fixture(&code).recipe;
    journal
        .append(&select_request(&recipe))
        .unwrap()
        .continue_value()
        .expect("selection must complete");
    let (namespace, _) = publish_unselected(journal, &code);
    journal
        .advance_family_generation(
            journal
                .analysis_summary()
                .unwrap()
                .continue_value()
                .expect("summary must complete")
                .revision,
            &[FamilyGeneration::FIRST],
        )
        .unwrap()
        .continue_value()
        .expect("generation advance must complete");
    publish_baseline_candidate(journal, &code);
    let NamespaceState::Pending {
        cause:
            PendingCause::BaselineUnavailable {
                candidate,
                evidence,
            },
    } = summary_of(journal, namespace).state
    else {
        panic!("the republished namespace must hold a candidate without a baseline");
    };
    (namespace, candidate, evidence)
}

fn confirmation(
    namespace: NamespaceId,
    candidate: precision_binary_model::InputIdentity,
    evidence: precision_claims::EvidenceAddress,
) -> AppendRequest {
    AppendRequest::builder()
        .attribution(person())
        .edits(Vec::new())
        .recovery_confirmations(vec![
            RecoveryConfirmation::builder()
                .namespace(namespace)
                .candidate(candidate)
                .evidence(evidence)
                .build(),
        ])
        .build()
}

#[test]
fn a_confirmation_bound_to_its_candidate_returns_the_namespace_to_current_support_and_clears_the_loss()
 {
    let project = Project::new();
    let (namespace, candidate, evidence) = selected_candidate(&project);
    let journal = &project.journal;
    journal
        .append(&confirmation(namespace, candidate, evidence))
        .unwrap()
        .continue_value()
        .expect("confirmation must complete");
    let summary = summary_of(journal, namespace);
    assert_eq!(summary.state, NamespaceState::Current);
    assert_eq!(summary.confirmed_content_digest, Some(candidate));
    assert!(
        matches!(
            journal
                .append(&confirmation(namespace, candidate, evidence))
                .unwrap(),
            std::ops::ControlFlow::Continue(AppendOutcome::Unchanged)
        ),
        "a repeat of the completed confirmation changes nothing"
    );
    let outcome = publish_again(journal);
    assert!(
        matches!(outcome, PublicationOutcome::Unchanged { .. }),
        "the baseline is established, so the same output is no candidate again: {outcome:?}"
    );
    let (project, record) = project.read_closed(|store| {
        store
            .read()
            .unwrap()
            .get(TableName::new(STATE).unwrap(), &loss_key(namespace))
            .unwrap()
    });
    assert_eq!(record, None, "the loss record is cleared");
    assert_eq!(
        summary_of(&project.reopened().journal, namespace).state,
        NamespaceState::Current,
        "the reopened catalogue accepts the root total without the cleared record"
    );
}

#[test]
fn a_confirmation_bound_to_another_candidate_or_evidence_or_state_is_refused_and_changes_nothing() {
    let project = Project::new();
    let (namespace, candidate, evidence) = selected_candidate(&project);
    let journal = &project.journal;
    let before = status_evidence(journal);
    let other_digest = precision_binary_model::InputIdentity::of_content(b"another candidate");
    let other_evidence = precision_claims::EvidenceAddress::new(
        precision_binary_model::InputIdentity::of_content(b"another evidence"),
    );
    let wrong_candidate = journal
        .append(&confirmation(namespace, other_digest, evidence))
        .unwrap_err();
    assert!(
        matches!(
            &wrong_candidate,
            JournalError::Derived(DerivedError::RecoveryCandidateChanged { requested, held, .. })
                if *requested == other_digest && **held == candidate
        ),
        "{wrong_candidate:?}"
    );
    let wrong_evidence = journal
        .append(&confirmation(namespace, candidate, other_evidence))
        .unwrap_err();
    assert!(
        matches!(
            wrong_evidence,
            JournalError::Derived(DerivedError::RecoveryEvidenceChanged { .. })
        ),
        "{wrong_evidence:?}"
    );
    let absent = NamespaceId::new(precision_binary_model::InputIdentity::of_content(b"absent"));
    let unknown = journal
        .append(&confirmation(absent, candidate, evidence))
        .unwrap_err();
    assert!(
        matches!(
            &unknown,
            JournalError::Derived(DerivedError::NotPendingRecovery { state, .. }) if state == "absent"
        ),
        "{unknown:?}"
    );
    assert_eq!(
        status_evidence(journal).namespaces,
        before.namespaces,
        "no refused confirmation changed the catalogue"
    );
}

#[test]
fn a_confirmation_of_an_unselected_candidate_is_refused() {
    let project = Project::new();
    let journal = &project.journal;
    let code = call_then_memory_code();
    let (namespace, _) = publish_unselected(journal, &code);
    journal
        .advance_family_generation(
            journal
                .analysis_summary()
                .unwrap()
                .continue_value()
                .expect("summary must complete")
                .revision,
            &[FamilyGeneration::FIRST],
        )
        .unwrap()
        .continue_value()
        .expect("generation advance must complete");
    publish_baseline_candidate(journal, &code);
    let NamespaceState::Pending {
        cause:
            PendingCause::BaselineUnavailable {
                candidate,
                evidence,
            },
    } = summary_of(journal, namespace).state
    else {
        panic!("the republished namespace must hold a candidate without a baseline");
    };
    let refused = journal
        .append(&confirmation(namespace, candidate, evidence))
        .unwrap_err();
    assert!(
        matches!(
            &refused,
            JournalError::Derived(DerivedError::NotPendingRecovery { state, .. }) if state == "not selected"
        ),
        "{refused:?}"
    );
}
