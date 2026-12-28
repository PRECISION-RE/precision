use crate::common::{Project, assert_edit, input, name_claim, person};
use precision_attribution::TrackedAttribution;
use precision_claims::SourceClass;
use precision_journal::{AppendRequest, ConflictReviewRequest, ManifestEdit};
use precision_resource_bounds::ResourceBounds;

pub(super) fn conflicting_names(bounds: ResourceBounds) -> Project {
    let project = Project::with_bounds(bounds);
    let claims = [
        name_claim(0x1000, "first", SourceClass::DebugInformation),
        name_claim(0x1000, "second", SourceClass::DebugInformation),
    ];
    project
        .journal
        .append(
            &AppendRequest::builder()
                .attribution(person())
                .edits(claims.iter().map(assert_edit).collect())
                .manifest_edits(vec![ManifestEdit::add_input(input())])
                .build(),
        )
        .unwrap()
        .continue_value()
        .expect("append completed");
    project
}
pub(super) fn current_review(project: &Project) -> ConflictReviewRequest {
    let snapshot = project
        .journal
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot completed");
    let resolution = snapshot.resolution();
    let evidence = snapshot
        .current_conflicts()
        .unwrap()
        .continue_value()
        .expect("conflicts completed");
    assert_eq!(evidence.len(), resolution.conflicts().len());
    let conflict = evidence[0].conflict().clone();
    assert_eq!(&conflict, &resolution.conflicts()[0]);
    assert_eq!(
        evidence[0].policy(),
        snapshot.manifest().policy().for_fact(&conflict.fact())
    );
    assert_eq!(
        evidence[0]
            .claims()
            .iter()
            .map(precision_claims::Claim::id)
            .collect::<Vec<_>>(),
        conflict.claims()
    );
    ConflictReviewRequest::builder()
        .policy(
            snapshot
                .manifest()
                .policy()
                .for_fact(&conflict.fact())
                .clone(),
        )
        .conflict(conflict)
        .build()
}
pub(super) fn review_append(
    review: &ConflictReviewRequest,
    who: TrackedAttribution,
) -> AppendRequest {
    AppendRequest::builder()
        .attribution(who)
        .edits(Vec::new())
        .reviews(vec![review.clone()])
        .build()
}
