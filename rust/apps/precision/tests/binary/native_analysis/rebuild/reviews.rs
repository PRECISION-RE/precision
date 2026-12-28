//! The exact reviewed evidence remains attributable when another packaged build reconstructs its owners.

use std::path::Path;

use precision_contract::precision::analysis::v1 as native;
use precision_contract::precision::annotation::v1 as wire;
use precision_contract::precision::location::v1::ImageStage;

use super::super::support::{
    PRODUCED_MINIMUM_STRING_CHARACTERS, SELECTED_MINIMUM_STRING_CHARACTERS, invoke,
};
use super::{assert_checkpoint, read_witnesses, reconstruct_owners, select};
use crate::support::{BinaryProject, supplied_builds};

fn stage(stage: ImageStage) -> String {
    match stage {
        ImageStage::FileImage => "file-image".into(),
        ImageStage::RuntimeImage => "runtime-image".into(),
        _ => panic!("a reference must specify its image stage"),
    }
}

fn exclude_reference(project: &BinaryProject, namespace: &str) -> String {
    let claims: native::ListNativeNamespaceClaimsResponse = invoke(
        project,
        "direct",
        "list-native-namespace-claims",
        &["--namespace-id".into(), namespace.into()],
    );
    assert_eq!(claims.refusals, []);
    assert_eq!(claims.next_page_token, "");
    for claim in claims.claims {
        let Some(wire::claim_value::Value::CrossReference(reference)) = claim.value.value.as_ref()
        else {
            continue;
        };
        assert_eq!(
            reference.membership,
            wire::ReferenceMembership::REFERENCE_MEMBERSHIP_INCLUDED
        );
        let Some(wire::subject_ref::Subject::Address(subject)) =
            claim.fact.subject.subject.as_ref()
        else {
            panic!("a native reference must start at an address");
        };
        let kind = match reference.kind.as_known() {
            Some(wire::CrossReferenceKind::CROSS_REFERENCE_KIND_CALL) => "call",
            Some(wire::CrossReferenceKind::CROSS_REFERENCE_KIND_JUMP) => "jump",
            Some(wire::CrossReferenceKind::CROSS_REFERENCE_KIND_DATA) => "data",
            _ => panic!("a native reference must have a kind"),
        };
        let result: wire::DecideFactResponse = invoke(
            project,
            "direct",
            "decide-fact",
            &[
                "--subject-address-input".into(),
                subject.input.clone(),
                "--subject-address-stage".into(),
                stage(subject.stage.as_known().unwrap()),
                "--subject-address-address".into(),
                subject.address.to_string(),
                "--value-cross-reference-kind".into(),
                kind.into(),
                "--value-cross-reference-target-stage".into(),
                stage(reference.target.stage.as_known().unwrap()),
                "--value-cross-reference-target-address".into(),
                reference.target.address.to_string(),
                "--value-cross-reference-membership".into(),
                "excluded".into(),
            ],
        );
        assert!(result.receipt.is_set());
        return claim.id;
    }
    panic!("the import fixture must produce a qualified reference");
}

fn conflict(project: &BinaryProject, input: &str, native: &str) -> wire::ConflictDetails {
    let listed: wire::ListConflictsResponse = invoke(
        project,
        "direct",
        "conflicts",
        &["--input".into(), input.into()],
    );
    let mut matches = listed.details.into_iter().filter(|row| {
        row.current
            .as_option()
            .is_some_and(|current| current.claims.iter().any(|claim| claim.id == native))
            || row.reviews.iter().any(|review| {
                review
                    .evidence
                    .claims
                    .iter()
                    .any(|claim| claim.id == native)
            })
    });
    let row = matches.next().unwrap();
    assert!(row.history_refusal.is_none());
    assert_eq!(matches.next(), None);
    row
}

fn exercise_owners(first: &Path, second: &Path, minima: &[u32]) {
    let mut project = BinaryProject::with_executable(first);
    let input = project.load_image(
        "import-thunks.exe",
        &precision_fixtures::import_thunk_image(),
    );
    for &minimum in minima {
        select(&project, &input, minimum);
    }
    let owners = reconstruct_owners(&project, minima.len());
    let claim = exclude_reference(&project, &owners[0]);
    let original = conflict(&project, &input, &claim);
    let mut arguments = vec![
        "--conflict-id".into(),
        original.id.clone(),
        "--expected-revision".into(),
        original.current.revision.clone(),
    ];
    let receipt: wire::AcknowledgeConflictResponse =
        invoke(&project, "direct", "acknowledge-conflict", &arguments);
    assert!(receipt.receipt.is_set());
    let reviewed = conflict(&project, &input, &claim);
    assert_eq!(reviewed.reviews.len(), 1);
    assert_eq!(
        reviewed.reviews[0].state,
        wire::ConflictReviewState::CONFLICT_REVIEW_STATE_CURRENT
    );
    let old = &reviewed.current.analysis.namespaces;
    assert_eq!(old.len(), owners.len());
    let witnesses: Vec<_> = owners
        .iter()
        .map(|id| read_witnesses(&project, id))
        .collect();
    let head = project.git(&["rev-parse", "HEAD"]);
    project.set_executable(second);
    assert_eq!(reconstruct_owners(&project, minima.len()), owners);
    let current = conflict(&project, &input, &claim);
    assert_eq!(current.id, reviewed.id);
    assert_eq!(current.current.revision, reviewed.current.revision);
    assert_eq!(current.reviews, reviewed.reviews);
    assert_eq!(current.current.analysis.namespaces.len(), old.len());
    for (index, (before, after)) in old
        .iter()
        .zip(&current.current.analysis.namespaces)
        .enumerate()
    {
        assert_eq!(before.namespace_id, owners[index]);
        assert_eq!(before.namespace_id, after.namespace_id);
        assert_ne!(before.realisation, after.realisation);
        assert_eq!(before.evidence_address, after.evidence_address);
        assert_eq!(
            read_witnesses(&project, &after.namespace_id),
            witnesses[index]
        );
    }
    let repeated: wire::AcknowledgeConflictResponse =
        invoke(&project, "direct", "acknowledge-conflict", &arguments);
    assert_eq!(repeated, receipt);
    assert_checkpoint(&project, &head);

    arguments.extend(["--pick-claim".into(), claim.clone()]);
    resolve_and_repeat(&mut project, first, &owners, &input, &claim, &arguments);
}

fn resolve_and_repeat(
    project: &mut BinaryProject,
    first: &Path,
    owners: &[String],
    input: &str,
    claim: &str,
    arguments: &[String],
) {
    let resolved: wire::ResolveConflictResponse =
        invoke(project, "direct", "resolve-conflict", arguments);
    assert!(resolved.receipt.is_set());
    let saved = conflict(project, input, claim);
    assert_eq!(saved.reviews.len(), 2);
    assert!(
        saved
            .reviews
            .iter()
            .any(|review| review.resolution.is_set())
    );
    let resolved_head = project.git(&["rev-parse", "HEAD"]);
    project.set_executable(first);
    assert_eq!(reconstruct_owners(project, owners.len()), owners);
    let repeat: wire::ResolveConflictResponse =
        invoke(project, "direct", "resolve-conflict", arguments);
    assert_eq!(repeat, resolved);
    assert_eq!(conflict(project, input, claim).reviews, saved.reviews);
    assert_checkpoint(project, &resolved_head);
}

#[test]
#[ignore = "requires two independently produced native workspace bundles"]
fn two_builds_preserve_reviews_and_repeat_decisions_with_one_and_two_owners() {
    let directory = tempfile::tempdir().unwrap();
    let [(first, _), (second, _)] = supplied_builds(directory.path());
    exercise_owners(&first, &second, &[PRODUCED_MINIMUM_STRING_CHARACTERS]);
    exercise_owners(
        &first,
        &second,
        &[
            PRODUCED_MINIMUM_STRING_CHARACTERS,
            SELECTED_MINIMUM_STRING_CHARACTERS,
        ],
    );
}
