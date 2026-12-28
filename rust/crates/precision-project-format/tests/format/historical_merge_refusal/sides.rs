use precision_project_format::{
    HistoricalMergeError, HistoricalMergeFailure, MergeError, MergeEvidence, MergeFileRefusal,
    MergeRecord, MergeRecordError, MergeSide, ProjectManifest, encode_record,
};
use precision_resource_bounds::ResourceBounds;
use precision_version_control::RevisionId;

use super::common::{provenance, record, revision};

fn families(side: MergeSide) -> [MergeFileRefusal; 4] {
    [
        MergeFileRefusal::Entity { side },
        MergeFileRefusal::Manifest { side },
        MergeFileRefusal::Conflict { side },
        MergeFileRefusal::MergeReview { side },
    ]
}

fn virtual_failure(parents: Vec<RevisionId>, source: MergeFileRefusal) -> MergeEvidence {
    MergeEvidence::NotEvaluable {
        failure: Box::new(HistoricalMergeFailure::VirtualMerge {
            parents,
            path: crate::common::path_of(0x1000),
            source,
        }),
        resource: None,
    }
}

#[test]
fn canonical_virtual_parents_preserve_the_failed_contributor_identity() {
    for index in [0, 2] {
        for (source, expected) in families(MergeSide::Parent { index })
            .into_iter()
            .zip(families(MergeSide::Parent { index: 1 }))
        {
            let actual = record(virtual_failure(
                vec![revision('b'), revision('a'), revision('b')],
                source,
            ));
            let expected = record(virtual_failure(
                vec![revision('a'), revision('b')],
                expected,
            ));
            assert_eq!(
                actual, expected,
                "virtual contributor b must remain selected"
            );
            let bytes = actual.to_bytes_bounded(&ResourceBounds::default()).unwrap();
            assert_eq!(
                MergeRecord::parse(&bytes, &ResourceBounds::default()).unwrap(),
                actual
            );
        }
    }
}

#[test]
fn virtual_parent_arity_is_independent_of_the_original_merge_arity() {
    for source in families(MergeSide::Parent { index: 2 }) {
        let accepted = record(virtual_failure(
            vec![revision('a'), revision('b'), revision('d')],
            source,
        ));
        assert_eq!(accepted.provenance()[0].parents().len(), 2);
    }
    for parents in [vec![], vec![revision('a')]] {
        for index in [parents.len(), usize::MAX] {
            for source in families(MergeSide::Parent { index }) {
                assert!(matches!(MergeRecord::builder()
                    .merge(virtual_failure(parents.clone(), source))
                    .provenance(vec![provenance("0.0.21")])
                    .bounds(&ResourceBounds::default())
                    .build(), Err(MergeRecordError::NotEvaluableVirtualParent { index: found, parents: count })
                    if found == index && count == parents.len()));
            }
        }
    }
}

#[test]
fn original_parent_arity_is_checked_for_every_family_and_every_provenance() {
    for source in families(MergeSide::Parent { index: 2 }) {
        for failure in [
            HistoricalMergeFailure::FileEvaluation {
                revision: revision('c'),
                path: crate::common::path_of(0x1000),
                source,
            },
            HistoricalMergeFailure::ProjectFindings {
                revision: revision('c'),
                source,
            },
        ] {
            let bounds = ResourceBounds::default();
            let valid = precision_project_format::MergeProvenance::builder()
                .merge(revision('c'))
                .parents(vec![revision('a'), revision('b'), revision('d')])
                .recompute_version(precision_claims::ProducerVersion::new("0.0.21").unwrap())
                .build();
            let admitted = MergeRecord::builder()
                .merge(MergeEvidence::NotEvaluable {
                    failure: Box::new(failure),
                    resource: None,
                })
                .provenance(vec![valid])
                .bounds(&bounds)
                .build()
                .unwrap();
            assert!(matches!(
                MergeRecord::builder()
                    .merge(admitted.evidence().clone())
                    .provenance(vec![admitted.provenance()[0].clone(), provenance("0.0.22")])
                    .bounds(&bounds)
                    .build(),
                Err(MergeRecordError::NotEvaluableParent {
                    index: 2,
                    parents: 2
                })
            ));
            let mut wire = serde_json::to_value(&admitted).unwrap();
            wire["provenance"]
                .as_array_mut()
                .unwrap()
                .push(serde_json::to_value(provenance("0.0.22")).unwrap());
            assert!(matches!(
                MergeRecord::parse(&encode_record(&wire).unwrap(), &bounds),
                Err(MergeRecordError::NotEvaluableParent {
                    index: 2,
                    parents: 2
                })
            ));
            assert!(serde_json::from_value::<MergeRecord>(wire).is_err());
        }
    }
}

#[test]
fn runtime_virtual_projection_maps_the_original_position_before_sorting() {
    let bounds = ResourceBounds::default();
    let runtime = HistoricalMergeError::VirtualMerge {
        parents: vec![revision('b'), revision('a'), revision('b')],
        path: crate::common::path_of(0x1000),
        source: Box::new(MergeError::Manifest {
            side: MergeSide::Parent { index: 2 },
            source: ProjectManifest::parse(b"malformed", &bounds).unwrap_err(),
        })
        .into(),
    };
    let actual = record(MergeEvidence::NotEvaluable {
        failure: Box::new(HistoricalMergeFailure::from(&runtime)),
        resource: None,
    });
    let expected = record(virtual_failure(
        vec![revision('a'), revision('b')],
        MergeFileRefusal::Manifest {
            side: MergeSide::Parent { index: 1 },
        },
    ));
    assert_eq!(actual, expected);
}

#[test]
fn virtual_normalization_preserves_nonparent_sides_and_output_phases() {
    let sources = [
        MergeSide::Base,
        MergeSide::Ours,
        MergeSide::Theirs,
        MergeSide::Committed,
    ]
    .into_iter()
    .flat_map(families)
    .chain([
        MergeFileRefusal::Records,
        MergeFileRefusal::Path,
        MergeFileRefusal::WriteEntity,
        MergeFileRefusal::WriteManifest,
        MergeFileRefusal::ElementMismatch,
        MergeFileRefusal::ConflictMismatch,
        MergeFileRefusal::WriteConflict,
        MergeFileRefusal::WriteMergeReview,
    ]);
    for source in sources {
        let actual = record(virtual_failure(vec![revision('b'), revision('a')], source));
        assert_eq!(
            actual,
            record(virtual_failure(vec![revision('a'), revision('b')], source))
        );
    }
}
