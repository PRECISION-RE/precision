use std::error::Error;

use precision_project_format::{
    HistoricalMergeAttempt, HistoricalMergeError, HistoricalMergeFailure, MergeEvidence,
    MergeFileRefusal, MergeSide,
};
use precision_resource_bounds::ResourceBounds;

use super::common::{attempt, history};
use crate::history_fixture::{GraphRepository, HistoryProbe, canonical_families};

#[test]
fn every_canonical_family_and_original_side_has_a_persisted_refusal_and_runtime_cause() {
    for (path, valid) in canonical_families() {
        for (bad, side) in [
            (0, MergeSide::Base),
            (1, MergeSide::Parent { index: 0 }),
            (2, MergeSide::Parent { index: 1 }),
            (3, MergeSide::Committed),
        ] {
            let repository = GraphRepository::new();
            let versions = std::array::from_fn(|index| {
                if index == bad {
                    b"malformed\n".as_slice()
                } else {
                    valid.as_slice()
                }
            });
            let merge = history(&repository, &path, versions);
            let metadata = repository.metadata(&merge);
            let probe = HistoryProbe::builder().inner(&repository.connector).build();
            let HistoricalMergeAttempt::NotEvaluable(refusal) =
                attempt(&probe, &merge, &ResourceBounds::default()).unwrap()
            else {
                panic!("malformed historical input was evaluated");
            };
            assert_eq!(probe.metadata_read_count(), 1);
            let failure = match refusal.record().evidence() {
                MergeEvidence::NotEvaluable { failure, .. } => failure,
                other => panic!("unexpected evidence: {other:?}"),
            };
            let expected = match precision_project_format::ProjectFile::classify(&path).unwrap() {
                precision_project_format::ProjectFile::Entity(_) => {
                    MergeFileRefusal::Entity { side }
                }
                precision_project_format::ProjectFile::Manifest => {
                    MergeFileRefusal::Manifest { side }
                }
                precision_project_format::ProjectFile::Conflict(_) => {
                    MergeFileRefusal::Conflict { side }
                }
                precision_project_format::ProjectFile::MergeReview(_) => {
                    MergeFileRefusal::MergeReview { side }
                }
                precision_project_format::ProjectFile::Evidence(_) => {
                    panic!("this scenario builds no evidence path: {path}")
                }
            };
            assert_eq!(
                failure.as_ref(),
                &HistoricalMergeFailure::FileEvaluation {
                    revision: merge.clone(),
                    path: path.clone(),
                    source: expected
                }
            );
            let origin = &refusal.record().provenance()[0];
            assert_eq!(origin.merge(), &merge);
            assert_eq!(origin.parents(), metadata.parents());
            assert_eq!(origin.author(), Some(metadata.author()));
            assert_eq!(origin.committer(), Some(metadata.committer()));
            assert!(std::ptr::eq(
                refusal
                    .source()
                    .unwrap()
                    .downcast_ref::<HistoricalMergeError>()
                    .unwrap(),
                refusal.error()
            ));
            assert!(
                refusal
                    .error()
                    .source()
                    .unwrap()
                    .is::<precision_project_format::MergeError>()
            );
            let bytes = refusal
                .record()
                .to_bytes_bounded(&ResourceBounds::default())
                .unwrap();
            assert_eq!(
                precision_project_format::MergeRecord::parse(&bytes, &ResourceBounds::default())
                    .unwrap(),
                *refusal.record()
            );
        }
    }
}

#[test]
fn a_complete_clean_attempt_is_distinct_and_reads_original_metadata_once() {
    let repository = GraphRepository::new();
    let (path, valid) = canonical_families().remove(0);
    let merge = history(&repository, &path, [&valid; 4]);
    let probe = HistoryProbe::builder().inner(&repository.connector).build();
    let HistoricalMergeAttempt::Evaluated(evaluation) =
        attempt(&probe, &merge, &ResourceBounds::default()).unwrap()
    else {
        panic!("clean original merge was refused");
    };
    assert_eq!(evaluation.records(), []);
    assert_eq!(evaluation.provenance().merge(), &merge);
    assert_eq!(probe.metadata_read_count(), 1);
}
