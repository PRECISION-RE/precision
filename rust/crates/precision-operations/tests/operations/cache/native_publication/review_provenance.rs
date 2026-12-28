mod rebuild;

use super::super::support::{changed_build_parts, counting_parts, open};
use super::support::selected_native;
use crate::support::{TestOperations, Workspace, human};
use precision_claims::{
    Claim, ConflictResolutionAction, FactValue, Membership, NamespaceId, ReferenceAssertion,
};
use precision_journal::{AppendRequest, ConflictReviewRequest, JournalError, NamespaceState};
use precision_operations::{ConflictDetails, ConflictResolutionChoice, ConflictReviewState};
use precision_resource_bounds::ResourceBounds;
use std::sync::{Arc, atomic::AtomicUsize};

pub(super) fn seeded_qualified_conflict(
    workspace: &Workspace,
) -> (TestOperations, NamespaceId, Claim, ConflictDetails) {
    let (operations, _, namespace) = selected_native(workspace);
    let (original, details) = exclude_native_reference(&operations, namespace);
    (operations, namespace, original, details)
}

pub(super) fn exclude_native_reference(
    operations: &TestOperations,
    namespace: NamespaceId,
) -> (Claim, ConflictDetails) {
    let status = crate::support::complete_status(operations).unwrap();
    let original = status.catalog.namespaces[&namespace]
        .claims()
        .unwrap_or_default()
        .iter()
        .find(|claim| matches!(claim.content().value(), FactValue::CrossReferences { .. }))
        .unwrap()
        .clone();
    let FactValue::CrossReferences { assertion } = original.content().value() else {
        panic!("the native fixture must contain a qualified reference")
    };
    operations
        .decide_fact(
            original.content().element(),
            FactValue::CrossReferences {
                assertion: ReferenceAssertion::builder()
                    .reference(assertion.reference())
                    .membership(Membership::Excluded)
                    .build(),
            },
            &human("native-review-original", "alice"),
        )
        .unwrap()
        .continue_value()
        .expect("decision completed");
    let details = operations
        .conflict_details()
        .unwrap()
        .continue_value()
        .expect("conflict listing completed")
        .into_iter()
        .find(|details| {
            details
                .current()
                .is_some_and(|current| current.evidence().claims().contains(&original))
        })
        .unwrap();
    (original, details)
}

pub(super) fn acknowledged_examined_evidence(
    operations: &TestOperations,
    namespace: NamespaceId,
    details: &ConflictDetails,
    who: &precision_attribution::AttributionRecord,
) -> precision_claims::ExaminedAnalysis {
    let current = details.current().unwrap();
    let examined = current.evidence().analysis().unwrap().clone();
    let scope = crate::support::complete_status(operations)
        .unwrap()
        .catalog
        .namespaces[&namespace]
        .clone();
    assert_eq!(examined.namespaces.len(), 1);
    let precision_claims::ExaminedNamespaceEntry::Referenced(reference) = &examined.namespaces[0]
    else {
        panic!("the acknowledged analysis holds its evidence by reference");
    };
    let journal = operations.project().journal();
    assert!(
        journal
            .namespace_evidence(reference.address)
            .unwrap()
            .is_none()
    );
    assert!(
        journal
            .namespace_evidence_page(reference.address, 1)
            .unwrap()
            .continue_value()
            .unwrap()
            .is_none()
    );
    assert_eq!(
        journal
            .namespace_evidence_window(reference.address, None, 0)
            .unwrap()
            .continue_value()
            .unwrap()
            .unwrap(),
        []
    );
    let before = journal
        .namespace_evidence_window(reference.address, None, 1)
        .unwrap()
        .continue_value()
        .unwrap()
        .unwrap();
    let acknowledged = operations
        .acknowledge_conflict(details.id(), current.revision(), who)
        .unwrap()
        .continue_value()
        .expect("acknowledgement completed");
    assert_eq!(
        operations
            .acknowledge_conflict(details.id(), current.revision(), who)
            .unwrap()
            .continue_value()
            .expect("acknowledgement completed"),
        acknowledged
    );
    let history = operations
        .conflict_details()
        .unwrap()
        .continue_value()
        .expect("conflict listing completed");
    let acknowledged = history
        .iter()
        .find(|item| item.id() == details.id())
        .unwrap();
    assert_eq!(acknowledged.reviews().len(), 1);
    assert_eq!(
        acknowledged.reviews()[0].state(),
        ConflictReviewState::Current
    );
    assert_eq!(
        acknowledged.reviews()[0].acknowledgement().analysis(),
        Some(&examined)
    );
    assert_eq!(reference.namespace, namespace);
    assert_eq!(Some(reference.read_revision), scope.read_revision());
    let stored = journal
        .namespace_evidence(reference.address)
        .unwrap()
        .unwrap();
    assert_eq!(stored.len(), 1);
    assert_eq!(
        before,
        vec![(
            precision_journal::EvidencePosition::default(),
            stored[0].clone()
        )]
    );
    assert_eq!(stored[0].namespace, namespace);
    assert_eq!(stored[0].reads, scope.reads().unwrap().clone());
    assert_eq!(
        stored[0].qualification.references(),
        scope.qualification().as_ref().unwrap().references()
    );
    examined
}

#[test]
fn qualified_reviews_and_human_pins_keep_original_proofs_through_restart_and_undo() {
    let workspace = Workspace::new();
    let (operations, namespace, original, details) = seeded_qualified_conflict(&workspace);
    exercise_review(&workspace, operations, namespace, &original, &details);
}

#[expect(
    clippy::too_many_lines,
    reason = "one scenario walked step by step, its order being what it checks"
)]
pub(super) fn exercise_review(
    workspace: &Workspace,
    operations: TestOperations,
    namespace: NamespaceId,
    original: &Claim,
    details: &ConflictDetails,
) {
    let who = human("native-review-test", "bob");
    let examined = acknowledged_examined_evidence(&operations, namespace, details, &who);
    operations
        .rename_function(original.content().element(), "unrelated_name", &who)
        .unwrap()
        .continue_value()
        .expect("rename completed");
    let current = operations
        .conflict_details()
        .unwrap()
        .continue_value()
        .expect("conflict listing completed")
        .into_iter()
        .find(|item| item.id() == details.id())
        .unwrap();
    assert_eq!(
        current.current().unwrap().revision(),
        details.current().unwrap().revision()
    );
    let choice = ConflictResolutionChoice::PickClaim {
        claim: original.id(),
    };
    let receipt = operations
        .resolve_conflict(
            details.id(),
            current.current().unwrap().revision(),
            choice.clone(),
            &who,
        )
        .unwrap()
        .continue_value()
        .expect("resolution completed");
    let history = operations
        .conflict_details()
        .unwrap()
        .continue_value()
        .expect("conflict listing completed");
    let retained = history
        .iter()
        .find(|item| item.id() == details.id())
        .unwrap();
    let review = retained
        .reviews()
        .iter()
        .find(|review| review.acknowledgement().resolution().is_some())
        .unwrap();
    let acknowledgement = review.acknowledgement();
    assert_eq!(
        acknowledgement.analysis().unwrap().namespaces,
        examined.namespaces
    );
    let Some(ConflictResolutionAction::Claims { claims }) = acknowledgement.resolution() else {
        panic!("human pin must remain retained")
    };
    assert_eq!(
        claims[0].content().decision().unwrap().analysis(),
        acknowledgement.analysis()
    );
    let revision = review.revision();
    let saved = acknowledgement.clone();
    operations.end_session().unwrap();
    drop(operations);
    let operations = open(
        workspace,
        changed_build_parts(&Arc::new(AtomicUsize::new(0))),
        ResourceBounds::default(),
    );
    assert!(matches!(
        crate::support::complete_status(&operations)
            .unwrap()
            .catalog
            .namespaces[&namespace]
            .state()
            .clone(),
        NamespaceState::Pending { .. }
    ));
    let restored = operations
        .conflict_details()
        .unwrap()
        .continue_value()
        .expect("conflict listing completed");
    assert!(
        restored
            .iter()
            .flat_map(ConflictDetails::reviews)
            .any(|review| review.acknowledgement() == &saved)
    );
    assert_eq!(
        operations
            .resolve_conflict(details.id(), revision, choice, &who)
            .unwrap()
            .continue_value()
            .expect("resolution completed"),
        receipt
    );
    operations
        .undo(Some(receipt.sequence()), &who)
        .unwrap()
        .continue_value()
        .expect("history operation completed");
    assert!(matches!(
        crate::support::complete_status(&operations)
            .unwrap()
            .catalog
            .namespaces[&namespace]
            .state()
            .clone(),
        NamespaceState::Pending { .. }
    ));
    operations
        .redo(None, &who)
        .unwrap()
        .continue_value()
        .expect("history operation completed");
    assert!(
        operations
            .conflict_details()
            .unwrap()
            .continue_value()
            .expect("conflict listing completed")
            .iter()
            .flat_map(ConflictDetails::reviews)
            .any(|review| review.acknowledgement() == &saved)
    );
}

fn select_second_examined_owner(
    operations: &TestOperations,
    first: NamespaceId,
    original: &Claim,
    details: &ConflictDetails,
    who: &precision_attribution::AttributionRecord,
) -> (ConflictDetails, NamespaceId) {
    let input = original.content().element().input().unwrap();
    let second = operations
        .produce_native(input, &[], 5)
        .unwrap()
        .continue_value()
        .expect("native production completed")
        .namespace;
    let status = crate::support::complete_status(operations).unwrap();
    operations
        .select_native_analysis(input, &[], 5, status.revision, who)
        .unwrap()
        .continue_value()
        .expect("selection completed");
    let current = operations
        .conflict_details()
        .unwrap()
        .continue_value()
        .expect("conflict listing completed")
        .into_iter()
        .find(|item| item.id() == details.id())
        .unwrap();
    assert_eq!(
        current.current().unwrap().evidence().claims(),
        details.current().unwrap().evidence().claims()
    );
    assert_ne!(
        current.current().unwrap().revision(),
        details.current().unwrap().revision()
    );
    assert_eq!(
        current.reviews()[0].state(),
        ConflictReviewState::Superseded
    );
    let evidence = current.current().unwrap().evidence();
    let examined = evidence.analysis().unwrap();
    assert_eq!(examined.namespaces.len(), 2);
    let expected = std::collections::BTreeSet::from([first, second]);
    assert_eq!(
        examined
            .namespaces
            .iter()
            .map(precision_claims::ExaminedNamespaceEntry::namespace)
            .collect::<std::collections::BTreeSet<_>>(),
        expected
    );
    for held in &examined.namespaces {
        assert!(
            crate::support::complete_status(operations)
                .unwrap()
                .catalog
                .namespaces[&held.namespace()]
                .claims()
                .unwrap_or_default()
                .contains(original)
        );
    }
    (current, second)
}

/// Republishes the selected claims with additional observations made against the same snapshot.
pub(super) fn republish_with_reads(
    operations: &TestOperations,
    snapshot: &precision_journal::ArbitrationSnapshot,
    first: NamespaceId,
    additional: impl IntoIterator<Item = precision_claims::ReadSelector>,
) {
    republish(operations, snapshot, first, additional, |_| {});
}

fn republish(
    operations: &TestOperations,
    snapshot: &precision_journal::ArbitrationSnapshot,
    first: NamespaceId,
    additional: impl IntoIterator<Item = precision_claims::ReadSelector>,
    change: impl FnOnce(&mut precision_claims::NativeQualification),
) {
    let journal = operations.project().journal();
    let held = &snapshot.complete_catalog_for_tests().namespaces[&first];
    let capability = journal
        .register_native_producer(held.recipe().clone())
        .unwrap();
    let full = held.to_full(first).unwrap();
    let (resources, context) = super::support::retained_publication_run(operations.bounds(), &full);
    let mut selectors: Vec<_> = held
        .reads()
        .unwrap()
        .observations()
        .iter()
        .map(|observation| observation.selector().clone())
        .collect();
    let original_count = selectors.len();
    selectors.extend(additional);
    let std::ops::ControlFlow::Continue(reads) =
        snapshot.read_certificate(&selectors, &context).unwrap()
    else {
        panic!("certificate construction stopped without a reported failure")
    };
    if selectors.len() == original_count {
        assert_eq!(reads.observations(), full.reads.observations());
    }
    let mut qualification = full.qualification.unwrap();
    change(&mut qualification);
    journal
        .publish_namespace_fixture(
            &capability,
            snapshot.revision(),
            full.claims,
            reads,
            qualification,
            &precision_journal::PublicationResources::builder()
                .producer(&resources)
                .build(),
        )
        .unwrap()
        .continue_value()
        .expect("namespace publication completed");
}

#[test]
fn shared_claim_owners_and_changed_read_certificates_are_complete_writer_evidence() {
    let workspace = Workspace::new();
    let (operations, first, original, details) = seeded_qualified_conflict(&workspace);
    let who = human("native-review-test", "bob");
    acknowledged_examined_evidence(&operations, first, &details, &who);
    let (current, second) =
        select_second_examined_owner(&operations, first, &original, &details, &who);
    let evidence = current.current().unwrap().evidence();
    let examined = evidence.analysis().unwrap();
    let request = ConflictReviewRequest::builder()
        .conflict(evidence.conflict().clone())
        .policy(evidence.policy().clone())
        .analysis(examined.clone())
        .build();
    let journal = operations.project().journal();
    // The complete read: writer evidence is rebuilt from every part of the namespace.
    let snapshot = journal
        .complete_analysis_status_for_tests()
        .unwrap()
        .continue_value()
        .expect("analysis status completed")
        .arbitration;
    republish_with_reads(
        &operations,
        &snapshot,
        first,
        [precision_claims::ReadSelector::Upstream { namespace: second }],
    );
    let changed = operations
        .conflict_details()
        .unwrap()
        .continue_value()
        .expect("conflict listing completed")
        .into_iter()
        .find(|item| item.id() == details.id())
        .unwrap();
    assert_eq!(
        changed.current().unwrap().evidence().claims(),
        evidence.claims()
    );
    assert_ne!(
        changed.current().unwrap().revision(),
        current.current().unwrap().revision()
    );
    let before = journal.last_sequence().unwrap();
    let error = journal
        .append(
            &AppendRequest::builder()
                .attribution(operations.tracking_level().project(&who))
                .edits(Vec::new())
                .reviews(vec![request])
                .build(),
        )
        .unwrap_err();
    assert!(
        matches!(error, JournalError::ConflictReviewAnalysisChanged { conflict, expected, actual }
        if conflict == details.id() && expected.as_deref() == Some(examined)
            && actual.as_deref() == changed.current().unwrap().evidence().analysis())
    );
    assert_eq!(journal.last_sequence().unwrap(), before);
    let changed = changed.current().unwrap().evidence();
    let omitted = ConflictReviewRequest::builder()
        .conflict(changed.conflict().clone())
        .policy(changed.policy().clone())
        .build();
    assert!(matches!(
        journal.append(
            &AppendRequest::builder()
                .attribution(operations.tracking_level().project(&who))
                .edits(Vec::new())
                .reviews(vec![omitted])
                .build()
        ),
        Err(JournalError::ConflictReviewAnalysisChanged {
            expected: None,
            actual: Some(_),
            ..
        })
    ));
    assert_eq!(journal.last_sequence().unwrap(), before);
}

fn discard_catalog_root(workspace: &Workspace) {
    use precision_store::{Store, StoreRead, StoreWriter, TableName};
    let store = precision_store_redb::RedbStore::open(
        &workspace
            .root()
            .join(precision_project::constants::LOCAL_STATE_DIRECTORY)
            .join(precision_project::constants::STORE_FILE_NAME),
    )
    .unwrap();
    let table = TableName::new("derived-catalog-g1").unwrap();
    let mut writer = store.write().unwrap();
    assert_ne!(writer.get(table, b"current").unwrap(), None);
    let state = TableName::new("state").unwrap();
    assert_ne!(writer.get(state, b"derived-initialized").unwrap(), None);
    let discarded = precision_journal::DerivedDiscard::purge(&mut writer).unwrap();
    assert_eq!(discarded.catalog, 1);
    assert!(discarded.attestations > 0);
    assert!(discarded.initialized_marker);
    assert_eq!(writer.get(table, b"current").unwrap(), None);
    assert_eq!(writer.get(state, b"derived-initialized").unwrap(), None);
    writer.commit().unwrap();
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "one scenario walked step by step, its order being what it checks"
)]
fn actual_catalog_loss_preserves_canonical_pins_and_their_original_examined_proofs() {
    let workspace = Workspace::new();
    let (operations, namespace, original, details) = seeded_qualified_conflict(&workspace);
    let who = human("native-review-test", "bob");
    let choice = ConflictResolutionChoice::PickClaim {
        claim: original.id(),
    };
    let receipt = operations
        .resolve_conflict(
            details.id(),
            details.current().unwrap().revision(),
            choice.clone(),
            &who,
        )
        .unwrap()
        .continue_value()
        .expect("resolution completed");
    let history = operations
        .conflict_details()
        .unwrap()
        .continue_value()
        .expect("conflict listing completed");
    let saved = history
        .iter()
        .find(|item| item.id() == details.id())
        .unwrap()
        .reviews()[0]
        .clone();
    let old_incarnation = saved
        .acknowledgement()
        .analysis()
        .unwrap()
        .revision
        .incarnation;
    operations.end_session().unwrap();
    drop(operations);
    discard_catalog_root(&workspace);
    let operations = open(
        &workspace,
        counting_parts(&Arc::new(AtomicUsize::new(0))),
        ResourceBounds::default(),
    );
    let fresh = crate::support::complete_status(&operations).unwrap();
    assert_ne!(fresh.revision.incarnation, old_incarnation);
    assert!(!fresh.catalog.namespaces.contains_key(&namespace));
    assert!(
        fresh
            .selected
            .iter()
            .any(|selection| selection.namespace == namespace)
    );
    let restored = operations
        .conflict_details()
        .unwrap()
        .continue_value()
        .expect("conflict listing completed");
    assert!(
        restored
            .iter()
            .flat_map(ConflictDetails::reviews)
            .any(|review| review == &saved)
    );
    let Some(ConflictResolutionAction::Claims { claims }) = saved.acknowledgement().resolution()
    else {
        panic!("human action must survive catalog loss")
    };
    assert!(
        operations
            .claims(original.content().element())
            .unwrap()
            .continue_value()
            .expect("claims completed")
            .contains(&claims[0])
    );
    assert_eq!(
        operations
            .resolve_conflict(details.id(), saved.revision(), choice, &who)
            .unwrap()
            .continue_value()
            .expect("resolution completed"),
        receipt
    );
    assert_eq!(
        operations
            .recompute_selected()
            .unwrap()
            .continue_value()
            .expect("recompute completed")
            .len(),
        1
    );
    let rebuilt = crate::support::complete_status(&operations).unwrap();
    assert_eq!(
        rebuilt.catalog.namespaces[&namespace].state().clone(),
        NamespaceState::Current
    );
    assert_eq!(
        rebuilt.catalog.namespaces[&namespace]
            .read_revision()
            .unwrap()
            .incarnation,
        fresh.revision.incarnation
    );
    assert!(
        operations
            .conflict_details()
            .unwrap()
            .continue_value()
            .expect("conflict listing completed")
            .iter()
            .flat_map(ConflictDetails::reviews)
            .any(|review| review == &saved)
    );
}

#[test]
fn examined_query_retention_obeys_actual_entry_and_memory_bounds_without_mutation() {
    use precision_resource_bounds::{ResourceBound, ResourceBoundError};
    let workspace = Workspace::new();
    let (operations, _, _, _) = seeded_qualified_conflict(&workspace);
    let snapshot = operations
        .project()
        .journal()
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot completed");
    let identity_refusal = precision_journal::ArbitrationSnapshot::builder()
        .manifest(snapshot.manifest().clone())
        .entities(snapshot.entities().to_vec())
        .sequence(snapshot.sequence())
        .catalog(snapshot.complete_catalog_for_tests().clone())
        .bounds(ResourceBounds::builder().pass_memory_bytes(1).build())
        .clock(std::sync::Arc::new(precision_clock::SystemClock))
        .build()
        .unwrap_err();
    let hash_frame = (size_of::<precision_project_format::HashSink>()
        + size_of::<(
            &precision_claims::SelectedAnalysisSet,
            &dyn precision_wire_model::WireValue,
        )>()) as u64;
    assert!(
        matches!(
            identity_refusal,
            precision_journal::DerivedError::Bound(ResourceBoundError::LimitReached {
                bound: ResourceBound::PassMemory,
                limit: 1,
                attempted
            }) if attempted == hash_frame
        ),
        "unexpected identity refusal: {identity_refusal:?}"
    );
    let claim_bytes = size_of::<Claim>() as u64;
    for (bounds, required) in [
        (
            ResourceBounds::builder().entry_count(0).build(),
            ResourceBound::EntryCount,
        ),
        (
            ResourceBounds::builder()
                .pass_memory_bytes(claim_bytes)
                .build(),
            ResourceBound::PassMemory,
        ),
    ] {
        let limited = precision_journal::ArbitrationSnapshot::builder()
            .manifest(snapshot.manifest().clone())
            .entities(snapshot.entities().to_vec())
            .sequence(snapshot.sequence())
            .catalog(snapshot.complete_catalog_for_tests().clone())
            .bounds(bounds)
            .clock(std::sync::Arc::new(precision_clock::SystemClock))
            .build()
            .unwrap();
        let error = limited.current_conflicts().unwrap_err();
        assert!(
            matches!(error, JournalError::Derived(precision_journal::DerivedError::Graph(
                precision_pass_host::PassStop::Bound(ResourceBoundError::LimitReached { bound, limit, attempted })
            )) if bound == required && match required {
                ResourceBound::EntryCount => limit == 0 && attempted > limit,
                ResourceBound::PassMemory => limit == claim_bytes && attempted > limit,
                _ => false,
            })
        );
    }
    assert_eq!(
        crate::support::complete_status(&operations)
            .unwrap()
            .revision,
        snapshot.revision()
    );
}

/// Read views tried for the second review; the first one that orders that review last is kept.
const LATER_READ_VIEW_STEPS: u64 = 8;

#[test]
fn a_historical_repeat_pairs_with_the_review_whose_examined_evidence_it_repeats() {
    // The review revision ignores the read view, so both reviews share the expected revision.
    // The second review holds the same evidence under a later read view and is the last candidate.
    let workspace = Workspace::new();
    let (operations, _namespace, original, details) = seeded_qualified_conflict(&workspace);
    let revision = details.current().unwrap().revision();
    let who = human("cli", "reviewer");
    let choice = ConflictResolutionChoice::PickClaim {
        claim: original.id(),
    };
    operations
        .resolve_conflict(details.id(), revision, choice.clone(), &who)
        .unwrap()
        .continue_value()
        .expect("resolution completed");
    let recorded = operations
        .conflict_details()
        .unwrap()
        .continue_value()
        .expect("conflict listing completed")
        .into_iter()
        .find(|item| item.id() == details.id())
        .unwrap()
        .reviews()[0]
        .acknowledgement()
        .clone();
    let base = recorded.analysis().cloned().unwrap();
    let second = precision_attribution::TrackingLevel::Complete
        .project(&human("native-review-second", "bob"));
    let file = (1..=LATER_READ_VIEW_STEPS)
        .find_map(|step| {
            let mut examined = base.clone();
            let precision_claims::ExaminedNamespaceEntry::Referenced(first) =
                &mut examined.namespaces[0]
            else {
                panic!("the recorded evidence is a reference");
            };
            let derived = first.read_revision.derived.get();
            first.read_revision.derived = precision_journal::Sequence::new(derived + step);
            let other = precision_claims::ConflictAcknowledgement::builder()
                .conflict(recorded.conflict().clone())
                .policy(recorded.policy().clone())
                .claims(recorded.claims().to_vec())
                .reviewed_by(second.clone())
                .maybe_analysis(Some(examined))
                .build()
                .unwrap();
            let file = precision_project_format::ConflictFile::new(
                recorded.conflict().id(),
                [recorded.clone(), other],
            )
            .unwrap();
            (file.acknowledgements().last().unwrap().reviewed_by() == &second).then_some(file)
        })
        .expect("a read view that orders the second review last");
    std::fs::write(
        workspace.root().join(
            precision_project_format::ConflictPath::for_conflict(recorded.conflict().id())
                .relative_path(),
        ),
        file.to_bytes().unwrap(),
    )
    .unwrap();
    let tree = precision_project_format::TreeReader::new(&ResourceBounds::default())
        .read(workspace.root())
        .unwrap();
    assert!(matches!(
        operations
            .project()
            .journal()
            .import_external(
                &tree,
                None,
                precision_attribution::TrackingLevel::Complete.project(&human("vcs", "external")),
            )
            .unwrap()
            .continue_value()
            .expect("external import completed"),
        precision_journal::AppendOutcome::Committed { .. }
    ));
    let sequence = operations.project().journal().last_sequence().unwrap();
    let repeated = operations
        .resolve_conflict(details.id(), revision, choice, &who)
        .unwrap()
        .continue_value()
        .expect("resolution completed");
    assert_eq!(repeated.sequence(), sequence);
    assert_eq!(
        operations.project().journal().last_sequence().unwrap(),
        sequence
    );
}

#[test]
fn acknowledged_evidence_files_outlive_their_undo() {
    let workspace = Workspace::new();
    let (operations, namespace, _original, details) = seeded_qualified_conflict(&workspace);
    let who = human("cli", "reviewer");
    let examined = acknowledged_examined_evidence(&operations, namespace, &details, &who);
    let precision_claims::ExaminedNamespaceEntry::Referenced(reference) = &examined.namespaces[0]
    else {
        panic!("the acknowledged analysis holds its evidence by reference");
    };
    let root = workspace.root().join(
        precision_project_format::EvidencePath::for_address(reference.address).relative_path(),
    );
    assert!(root.is_file());
    let sequence = operations.project().journal().last_sequence().unwrap();
    operations
        .undo(Some(sequence), &who)
        .unwrap()
        .continue_value()
        .expect("history operation completed");
    assert_eq!(
        operations
            .conflict_details()
            .unwrap()
            .continue_value()
            .expect("conflict listing completed")[0]
            .reviews()
            .len(),
        0
    );
    assert!(root.is_file());
    assert!(
        operations
            .project()
            .journal()
            .namespace_evidence(reference.address)
            .unwrap()
            .is_some()
    );
}

/// Changes the evidence address in the exact observed production envelope, leaving its immutable key intact.
fn tamper_stored_memo(workspace: &Workspace, namespace: NamespaceId, original: &str, other: &str) {
    use precision_binary_model::InputIdentity;
    use precision_store::{Store, StoreRead, StoreWriter, TableName};
    let store =
        precision_store_redb::RedbStore::open(&super::super::support::store_path(workspace))
            .unwrap();
    let table = TableName::new("derived-namespaces-g1").unwrap();
    let identity = namespace.identity();
    let reader = store.read().unwrap();
    let control = reader.get(table, identity.digest()).unwrap().unwrap();
    let control: serde_json::Value = serde_json::from_slice(&control).unwrap();
    let observed: InputIdentity = control["observed"].as_str().unwrap().parse().unwrap();
    let key = [identity.digest().as_slice(), observed.digest().as_slice()].concat();
    let envelope = reader.get(table, &key).unwrap().unwrap();
    drop(reader);
    let text = std::str::from_utf8(&envelope).unwrap();
    let original = format!("\"address\":\"{original}\"");
    let replacement = format!("\"address\":\"{other}\"");
    assert_eq!(original.len(), replacement.len());
    assert_eq!(text.matches(&original).count(), 1);
    let tampered = text.replacen(&original, &replacement, 1);
    let mut writer = store.write().unwrap();
    writer.put(table, &key, tampered.as_bytes()).unwrap();
    writer.commit().unwrap();
}

#[test]
fn a_stored_memo_naming_other_evidence_refuses_the_review_write() {
    let workspace = Workspace::new();
    let (operations, namespace, _original, details) = seeded_qualified_conflict(&workspace);
    let who = human("cli", "reviewer");
    let conflict = details.id();
    let current = details.current().unwrap();
    let revision = current.revision();
    let analysis = current.evidence().analysis().unwrap();
    let precision_claims::ExaminedNamespaceEntry::Referenced(reference) = &analysis.namespaces[0]
    else {
        panic!("the native conflict must refer to its admitted evidence");
    };
    assert_eq!(reference.namespace, namespace);
    drop(operations);
    let other = precision_claims::EvidenceAddress::new(
        precision_binary_model::InputIdentity::of_content(b"other evidence address"),
    );
    tamper_stored_memo(
        &workspace,
        namespace,
        &reference.address.identity().to_string(),
        &other.identity().to_string(),
    );
    let operations = open(
        &workspace,
        counting_parts(&Arc::new(AtomicUsize::new(0))),
        ResourceBounds::default(),
    );
    let journal = operations.project().journal();
    let before = journal
        .with_store_read_for_tests(precision_fixtures::read_table_rows)
        .unwrap();
    let error = operations
        .acknowledge_conflict(conflict, revision, &who)
        .unwrap_err();
    // Recovery withdraws the corrupt immutable edition before the review can reach its writer.
    assert!(
        matches!(&error, precision_operations::OperationError::Journal(cause)
            if matches!(cause.as_ref(), JournalError::UnknownConflict { conflict: actual } if *actual == conflict)),
        "{error:?}"
    );
    let after = journal
        .with_store_read_for_tests(precision_fixtures::read_table_rows)
        .unwrap();
    assert_eq!(after, before);
}
