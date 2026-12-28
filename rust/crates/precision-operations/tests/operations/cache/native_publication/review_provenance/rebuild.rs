//! A review follows the examined content across builds, catalogue replacement and human confirmation.

use super::{
    acknowledged_examined_evidence, changed_build_parts, discard_catalog_root, open,
    seeded_qualified_conflict, select_second_examined_owner,
};
use crate::support::{TestOperations, Workspace, complete_status, human};
use precision_binary_model::VirtualAddress;
use precision_claims::{
    ConflictId, ExaminedAnalysis, ExaminedNamespaceEntry, NativeQualificationRefusal,
};
use precision_journal::NamespaceState;
use precision_operations::{
    ConflictAttention, ConflictDetails, ConflictResolutionChoice, ConflictReviewState,
};
use precision_resource_bounds::ResourceBounds;
use std::sync::{Arc, atomic::AtomicUsize};

fn listed(operations: &TestOperations, id: ConflictId) -> ConflictDetails {
    operations
        .conflict_details()
        .unwrap()
        .continue_value()
        .unwrap()
        .into_iter()
        .find(|entry| entry.id() == id)
        .unwrap()
}

fn recomputed(workspace: &Workspace) -> TestOperations {
    let calls = Arc::new(AtomicUsize::new(0));
    let operations = open(
        workspace,
        changed_build_parts(&calls),
        ResourceBounds::default(),
    );
    let rebuilt = operations
        .recompute_selected()
        .unwrap()
        .continue_value()
        .unwrap();
    let status = complete_status(&operations).unwrap();
    assert_ne!(status.selected, []);
    assert_eq!(rebuilt.len(), status.selected.len());
    for selection in &status.selected {
        assert_eq!(
            status.catalog.namespaces[&selection.namespace].state(),
            &NamespaceState::Current,
        );
    }
    operations
}

fn assert_same_content(original: &ExaminedAnalysis, rebuilt: &ExaminedAnalysis) {
    assert_eq!(original.namespaces.len(), rebuilt.namespaces.len());
    assert_ne!(original.namespaces, []);
    for (before, after) in original.namespaces.iter().zip(&rebuilt.namespaces) {
        let (ExaminedNamespaceEntry::Referenced(first), ExaminedNamespaceEntry::Referenced(next)) =
            (before, after)
        else {
            panic!("native reviews use stored references");
        };
        assert_eq!(first.namespace, next.namespace);
        assert_eq!(first.digest, next.digest);
        assert_eq!(first.address, next.address);
        assert_ne!(first.realisation, next.realisation);
    }
}

fn reviewed_owners(second_owner: bool) {
    let workspace = Workspace::new();
    let (operations, first, original, details) = seeded_qualified_conflict(&workspace);
    let who = human("native-review-test", "bob");
    acknowledged_examined_evidence(&operations, first, &details, &who);
    let chosen = if second_owner {
        let (both, _) = select_second_examined_owner(&operations, first, &original, &details, &who);
        let revision = both.current().unwrap().revision();
        operations
            .acknowledge_conflict(details.id(), revision, &who)
            .unwrap()
            .continue_value()
            .unwrap();
        both
    } else {
        details
    };
    let id = chosen.id();
    let current = chosen.current().unwrap();
    let examined = current.evidence().analysis().unwrap();
    let revision = current.revision();
    let original_reviews = listed(&operations, id);
    let sequence = operations.project().journal().last_sequence().unwrap();
    operations.end_session().unwrap();
    drop(operations);

    let mut previous_incarnation = examined.revision.incarnation;
    for replace_catalogue in [false, true] {
        if replace_catalogue {
            discard_catalog_root(&workspace);
        }
        let rebuilt = recomputed(&workspace);
        let restored = listed(&rebuilt, id);
        let present = restored.current().unwrap();
        assert_eq!(present.revision(), revision);
        assert_eq!(present.attention(), ConflictAttention::Acknowledged);
        assert_eq!(restored.reviews(), original_reviews.reviews());
        assert_eq!(
            restored
                .reviews()
                .iter()
                .filter(|item| item.state() == ConflictReviewState::Current)
                .count(),
            1,
        );
        let fresh = present.evidence().analysis().unwrap();
        assert_same_content(examined, fresh);
        if replace_catalogue {
            assert_ne!(fresh.revision.incarnation, previous_incarnation);
        }
        previous_incarnation = fresh.revision.incarnation;
        rebuilt
            .acknowledge_conflict(id, revision, &who)
            .unwrap()
            .continue_value()
            .unwrap();
        assert_eq!(
            rebuilt.project().journal().last_sequence().unwrap(),
            sequence
        );
        assert_eq!(listed(&rebuilt, id).reviews(), original_reviews.reviews());
        rebuilt.end_session().unwrap();
    }
}

#[test]
fn one_owner_keeps_its_acknowledgement_across_rebuild_and_catalogue_loss() {
    reviewed_owners(false);
}

#[test]
fn two_owners_keep_only_the_joint_acknowledgement_current_after_rebuild_and_catalogue_loss() {
    reviewed_owners(true);
}

#[test]
fn a_repeated_pick_after_recomputation_keeps_the_original_claim_and_writes_no_history() {
    let workspace = Workspace::new();
    let (operations, _, original, details) = seeded_qualified_conflict(&workspace);
    let who = human("native-review-test", "bob");
    let conflict = details.id();
    let revision = details.current().unwrap().revision();
    let choice = ConflictResolutionChoice::PickClaim {
        claim: original.id(),
    };
    let receipt = operations
        .resolve_conflict(conflict, revision, choice.clone(), &who)
        .unwrap()
        .continue_value()
        .unwrap();
    let before = listed(&operations, conflict);
    let element = original.content().element();
    let claims = operations
        .claims(element)
        .unwrap()
        .continue_value()
        .unwrap();
    let sequence = operations.project().journal().last_sequence().unwrap();
    operations.end_session().unwrap();
    drop(operations);
    let rebuilt = recomputed(&workspace);
    let result = rebuilt
        .resolve_conflict(conflict, revision, choice, &who)
        .unwrap()
        .continue_value()
        .unwrap();
    assert_eq!(result, receipt);
    assert_eq!(
        rebuilt.project().journal().last_sequence().unwrap(),
        sequence
    );
    assert_eq!(
        rebuilt.claims(element).unwrap().continue_value().unwrap(),
        claims
    );
    assert_eq!(listed(&rebuilt, conflict).reviews(), before.reviews());
}

#[test]
fn confirming_a_refusal_only_change_reopens_the_review_with_the_same_participants() {
    let workspace = Workspace::new();
    let (operations, namespace, _, details) = seeded_qualified_conflict(&workspace);
    let who = human("native-review-test", "bob");
    let previous = acknowledged_examined_evidence(&operations, namespace, &details, &who);
    let journal = operations.project().journal();
    let snapshot = journal
        .complete_analysis_status_for_tests()
        .unwrap()
        .continue_value()
        .unwrap()
        .arbitration;
    super::republish(&operations, &snapshot, namespace, [], |qualification| {
        qualification
            .refusals
            .push(NativeQualificationRefusal::UnprovenRoot {
                address: VirtualAddress::new(precision_fixtures::SMALL_IMAGE_TEXT_ADDRESS + 0x20),
            });
    });
    let drifted = complete_status(&operations).unwrap();
    assert!(matches!(
        drifted.catalog.namespaces[&namespace].state(),
        NamespaceState::Pending {
            cause: precision_journal::PendingCause::Drift { .. }
        }
    ));
    operations
        .confirm_drifted_analysis(namespace, drifted.revision, &who)
        .unwrap()
        .continue_value()
        .unwrap();
    let restored = listed(&operations, details.id());
    let current = restored.current().unwrap();
    let original = details.current().unwrap();
    assert_eq!(current.evidence().claims(), original.evidence().claims());
    assert_eq!(current.evidence().policy(), original.evidence().policy());
    assert_ne!(current.revision(), original.revision());
    assert_eq!(current.attention(), ConflictAttention::Open);
    assert_eq!(restored.reviews().len(), 1);
    let retained = &restored.reviews()[0];
    assert_eq!(retained.acknowledgement().analysis(), Some(&previous));
    assert_eq!(retained.state(), ConflictReviewState::Superseded);
}

#[test]
fn shared_evidence_enters_its_first_checkpoint_and_survives_review_undo() {
    use precision_project_format::{EvidencePath, ProjectFile};
    let workspace = Workspace::new();
    let (operations, namespace, _, details) = seeded_qualified_conflict(&workspace);
    let journal = operations.project().journal();
    let before = journal.last_sequence().unwrap();
    let first = human("native-review-test", "alice");
    acknowledged_examined_evidence(&operations, namespace, &details, &first);
    let first_review = journal.last_sequence().unwrap();
    let files = journal.entry(first_review).unwrap().unwrap();
    assert!(
        files.evidence().len() >= 2,
        "one root and at least one chunk"
    );
    let second = human("second-review", "bob");
    operations
        .acknowledge_conflict(details.id(), details.current().unwrap().revision(), &second)
        .unwrap()
        .continue_value()
        .unwrap();
    let next = journal.last_sequence().unwrap();
    assert_ne!(first_review, next);
    assert_eq!(listed(&operations, details.id()).reviews().len(), 2);

    let earlier_tree = journal.tree_through(before).unwrap();
    let first_tree = journal.tree_through(first_review).unwrap();
    for change in files.evidence() {
        let file = ProjectFile::Evidence(EvidencePath::for_address(change.address()));
        assert!(!earlier_tree.contains_key(&file));
        assert_eq!(first_tree[&file], change.bytes());
    }
    operations.end_session().unwrap();
    assert_eq!(journal.checkpointed_through().unwrap(), next);
    let directory = precision_project_format::constants::PROJECT_DIRECTORY;
    assert_eq!(
        workspace.git(&[
            "status",
            "--porcelain",
            "--untracked-files=all",
            "--",
            directory
        ]),
        ""
    );
    let check_saved_files = || {
        for change in files.evidence() {
            let path = EvidencePath::for_address(change.address()).relative_path();
            assert_eq!(
                workspace.git(&["show", &format!("HEAD:{path}")]).as_bytes(),
                change.bytes()
            );
        }
    };
    check_saved_files();

    operations
        .undo(Some(next), &second)
        .unwrap()
        .continue_value()
        .unwrap();
    operations
        .undo(Some(first_review), &first)
        .unwrap()
        .continue_value()
        .unwrap();
    operations.end_session().unwrap();
    assert_eq!(listed(&operations, details.id()).reviews(), []);
    check_saved_files();
}
