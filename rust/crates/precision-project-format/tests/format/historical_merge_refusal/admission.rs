use precision_project_format::{
    HistoricalMergeFailure, MergeEvidence, MergeRecord, MergeRecordError, ProjectMergeEvidence,
};
use precision_resource_bounds::{ResourceBound, ResourceBoundError, ResourceBounds};

use super::common::{provenance, record, revision};

fn evidence() -> MergeEvidence {
    MergeEvidence::NotEvaluable {
        failure: Box::new(HistoricalMergeFailure::ManifestAbsent {
            revision: revision('c'),
        }),
        resource: None,
    }
}

#[test]
fn identity_excludes_evaluator_version_and_unions_original_provenance() {
    let bounds = ResourceBounds::default();
    let first = record(evidence());
    let second = MergeRecord::builder()
        .merge(evidence())
        .provenance(vec![provenance("0.0.22")])
        .bounds(&bounds)
        .build()
        .unwrap();
    assert_eq!(first.identity().unwrap(), second.identity().unwrap());
    let union = first.union_provenance(&second, &bounds).unwrap();
    assert_eq!(union.provenance().len(), 2);
    assert_eq!(union, second.union_provenance(&first, &bounds).unwrap());
    assert!(union.evidence().is_evaluation());
    assert!(union.evidence().element().is_none());
}

#[test]
fn missing_nonmerge_and_mismatched_original_provenance_are_refused() {
    let bounds = ResourceBounds::default();
    assert!(matches!(
        MergeRecord::builder()
            .merge(evidence())
            .bounds(&bounds)
            .build(),
        Err(MergeRecordError::EvaluationProvenanceAbsent)
    ));
    let origin = nonmerge_provenance();
    assert!(matches!(
        MergeRecord::builder()
            .merge(evidence())
            .provenance(vec![origin])
            .bounds(&bounds)
            .build(),
        Err(MergeRecordError::EvaluationParentCount { count: 0 })
    ));
    let wrong = MergeEvidence::NotEvaluable {
        failure: Box::new(HistoricalMergeFailure::ManifestAbsent {
            revision: revision('d'),
        }),
        resource: None,
    };
    assert!(matches!(
        MergeRecord::builder()
            .merge(wrong)
            .provenance(vec![provenance("0.0.21")])
            .bounds(&bounds)
            .build(),
        Err(MergeRecordError::NotEvaluableRevision { .. })
    ));
}

#[test]
fn refusal_cannot_name_a_parent_outside_its_original_merge_arity() {
    let evidence = MergeEvidence::NotEvaluable {
        failure: Box::new(HistoricalMergeFailure::FileEvaluation {
            revision: revision('c'),
            path: crate::common::path_of(0x1000),
            source: precision_project_format::MergeFileRefusal::Entity {
                side: precision_project_format::MergeSide::Parent { index: 2 },
            },
        }),
        resource: None,
    };
    assert!(matches!(
        MergeRecord::builder()
            .merge(evidence)
            .provenance(vec![provenance("0.0.21")])
            .bounds(&ResourceBounds::default())
            .build(),
        Err(MergeRecordError::NotEvaluableParent {
            index: 2,
            parents: 2
        })
    ));
}

#[test]
fn refusal_is_never_a_complete_semantic_leaf_of_a_project_aggregate() {
    let comparison = ProjectMergeEvidence::builder()
        .parents(vec![None])
        .subjects(vec![evidence()])
        .build();
    assert!(matches!(
        MergeRecord::builder()
            .merge(MergeEvidence::ProjectEvaluation {
                comparison: Box::new(comparison)
            })
            .provenance(vec![provenance("0.0.21")])
            .bounds(&ResourceBounds::default())
            .build(),
        Err(MergeRecordError::ProjectEvaluationNotEvaluable)
    ));
}

#[test]
fn impossible_resource_failures_are_refused_and_real_u64_values_roundtrip_as_text() {
    let failure = Box::new(HistoricalMergeFailure::ProjectFindings {
        revision: revision('c'),
        source: precision_project_format::MergeFileRefusal::Records,
    });
    for resource in [
        ResourceBoundError::LimitReached {
            bound: ResourceBound::ProjectRecordSize,
            limit: 10,
            attempted: 10,
        },
        ResourceBoundError::AccountingOverflow {
            bound: ResourceBound::ProjectRecordCount,
            current: 1,
            additional: 1,
        },
        ResourceBoundError::MultiplicationOverflow {
            bound: ResourceBound::PassMemory,
            multiplicand: 1,
            multiplier: 2,
            maximum: u64::MAX,
        },
        ResourceBoundError::RepresentationOverflow {
            bound: ResourceBound::PassMemory,
            value: 2,
            maximum: 2,
        },
    ] {
        assert!(matches!(
            MergeRecord::builder()
                .merge(MergeEvidence::NotEvaluable {
                    failure: failure.clone(),
                    resource: Some(resource)
                })
                .provenance(vec![provenance("0.0.21")])
                .bounds(&ResourceBounds::default())
                .build(),
            Err(MergeRecordError::NotEvaluableResource { .. })
        ));
    }
    let resource = ResourceBoundError::AccountingOverflow {
        bound: ResourceBound::ProjectRecordCount,
        current: u64::MAX,
        additional: 1,
    };
    let record = record(MergeEvidence::NotEvaluable {
        failure,
        resource: Some(resource),
    });
    let bytes = record.to_bytes_bounded(&ResourceBounds::default()).unwrap();
    let json: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(json["merge"]["resource"]["current"], u64::MAX.to_string());
    assert_eq!(
        MergeRecord::parse(&bytes, &ResourceBounds::default()).unwrap(),
        record
    );
}

#[test]
fn target_width_arithmetic_refusals_preserve_their_exact_canonical_fields() {
    for resource in [
        ResourceBoundError::MultiplicationOverflow {
            bound: ResourceBound::PassMemory,
            multiplicand: u64::MAX,
            multiplier: 2,
            maximum: u64::MAX,
        },
        ResourceBoundError::MultiplicationOverflow {
            bound: ResourceBound::PassMemory,
            multiplicand: u64::from(u32::MAX),
            multiplier: 2,
            maximum: u64::from(u32::MAX),
        },
        ResourceBoundError::RepresentationOverflow {
            bound: ResourceBound::EntryCount,
            value: u64::MAX,
            maximum: u64::from(u32::MAX),
        },
    ] {
        let expected = record(MergeEvidence::NotEvaluable {
            failure: Box::new(HistoricalMergeFailure::ProjectFindings {
                revision: revision('c'),
                source: precision_project_format::MergeFileRefusal::Records,
            }),
            resource: Some(resource),
        });
        let bytes = expected
            .to_bytes_bounded(&ResourceBounds::default())
            .unwrap();
        let json: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(
            json["merge"]["resource"],
            serde_json::to_value(resource).unwrap()
        );
        assert_eq!(
            MergeRecord::parse(&bytes, &ResourceBounds::default()).unwrap(),
            expected
        );
    }
}

#[test]
fn common_ancestor_failure_identity_is_independent_of_query_order_and_duplicates() {
    let first = record(MergeEvidence::NotEvaluable {
        failure: Box::new(HistoricalMergeFailure::OctopusBase {
            parents: vec![revision('b'), revision('a'), revision('b')],
        }),
        resource: None,
    });
    let second = record(MergeEvidence::NotEvaluable {
        failure: Box::new(HistoricalMergeFailure::OctopusBase {
            parents: vec![revision('a'), revision('b')],
        }),
        resource: None,
    });
    assert_eq!(first, second);
}

fn nonmerge_provenance() -> precision_project_format::MergeProvenance {
    precision_project_format::MergeProvenance::builder()
        .merge(revision('c'))
        .parents(vec![])
        .recompute_version(precision_claims::ProducerVersion::new("0.0.21").unwrap())
        .build()
}
