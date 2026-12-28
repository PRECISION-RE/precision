use precision_project_format::{
    FileMerge, HistoricalMergeFailure, ManifestMergeRecords, MergeEvidence, MergeResolution,
    MergeReviewError, MergeReviewFile, MergeSubjectKind, ProjectFile, ProjectManifest,
};
use precision_resource_bounds::ResourceBounds;

use super::common::{record, revision};
use crate::common::merge_review;

#[test]
fn refusal_is_carried_in_canonical_manifests_without_a_fresh_driver_conflict() {
    let record = record(MergeEvidence::NotEvaluable {
        failure: Box::new(HistoricalMergeFailure::ManifestAbsent {
            revision: revision('c'),
        }),
        resource: None,
    });
    let manifest = ProjectManifest::builder()
        .merge_records(ManifestMergeRecords::new(vec![record.clone()]).unwrap())
        .build();
    let plain = ProjectManifest::builder().build().to_bytes().unwrap();
    let carried = manifest.to_bytes().unwrap();
    for (left, right) in [(&carried, &plain), (&plain, &carried)] {
        let merged = FileMerge::merge(
            &ProjectFile::manifest_path(),
            &plain,
            left,
            right,
            &ResourceBounds::default(),
        )
        .unwrap();
        assert!(!merged.conflicted());
        let parsed = ProjectManifest::parse(merged.bytes(), &ResourceBounds::default()).unwrap();
        assert_eq!(
            parsed.merge_records().records(),
            std::slice::from_ref(&record)
        );
    }
}

#[test]
fn immutable_attention_review_retains_refusal_but_never_applies_a_semantic_resolution() {
    let record = record(MergeEvidence::NotEvaluable {
        failure: Box::new(HistoricalMergeFailure::ManifestAbsent {
            revision: revision('c'),
        }),
        resource: None,
    });
    let review = merge_review(record.clone(), "reviewer", None).unwrap();
    assert_eq!(review.record(), &record);
    let file = MergeReviewFile::new(record.identity().unwrap(), [review]).unwrap();
    assert_eq!(
        MergeReviewFile::parse(
            file.record(),
            &file.to_bytes().unwrap(),
            &ResourceBounds::default()
        )
        .unwrap(),
        file
    );
    assert!(matches!(
        merge_review(
            record,
            "reviewer",
            Some(MergeResolution::Input { present: true })
        ),
        Err(MergeReviewError::ResolutionKind {
            expected: MergeSubjectKind::Project,
            found: MergeSubjectKind::Input
        })
    ));
}
