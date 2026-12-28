use precision_project_format::{
    ClaimState, EntityFile, EntityFileError, FileMerge, ManifestMergeRecords,
    ManifestMergeRecordsError, MergeEvidence, MergeProvenance, MergeRecord, MergeRecordError,
    MergeRecordId, MergeResolution, MergeReview, MergeReviewError, MergeSubjectDisposition,
    MergeSubjectKind, MergeValueEvidence, RecordError, encode_record,
};
use precision_resource_bounds::{ResourceBound, ResourceBoundError, ResourceBounds};

use crate::common::{element, merge_provenance, merge_record, merge_review, numbered_claim};

fn claim_evidence(
    parents: Vec<ClaimState>,
    committed: ClaimState,
    expected_record: Option<MergeRecordId>,
    has_record: bool,
) -> MergeEvidence {
    MergeEvidence::ClaimEvaluation {
        element: element(0x1000),
        claim: numbered_claim(0x1000, 0).id(),
        base: ClaimState::Active,
        comparison: Box::new(
            MergeValueEvidence::builder()
                .parents(parents)
                .recomputed(ClaimState::Retracted)
                .committed(committed)
                .maybe_recomputed_record(expected_record)
                .has_recomputed_record(has_record)
                .build(),
        ),
    }
}

fn record(
    evidence: MergeEvidence,
    provenance: Vec<MergeProvenance>,
) -> Result<MergeRecord, MergeRecordError> {
    MergeRecord::builder()
        .merge(evidence)
        .provenance(provenance)
        .bounds(&ResourceBounds::default())
        .build()
}

#[test]
fn canonical_evaluation_record_preserves_a_deleted_sole_claim() {
    let bounds = ResourceBounds::default();
    let expected = merge_record(0x1000, vec![]).identity().unwrap();
    let value = serde_json::json!({
        "merge": {
            "kind": "claim_evaluation",
            "element": element(0x1000),
            "claim": numbered_claim(0x1000, 0).id(),
            "base": ClaimState::Active,
            "comparison": {
                "parents": [ClaimState::Absent, ClaimState::Retracted],
                "recomputed": ClaimState::Retracted,
                "committed": ClaimState::Absent,
                "recomputed_record": expected,
                "has_recomputed_record": false,
            },
        },
        "provenance": [merge_provenance('c')],
    });
    let bytes = encode_record(&value).unwrap();
    let record = MergeRecord::parse(&bytes, &bounds).unwrap();
    assert_eq!(record.evidence().subject_kind(), MergeSubjectKind::Claim);
    assert_eq!(record.evidence().element(), Some(element(0x1000)));
    assert_eq!(record.to_bytes_bounded(&bounds).unwrap(), bytes);
    let file = EntityFile::builder()
        .element(element(0x1000))
        .claims([])
        .records(vec![record])
        .build()
        .unwrap();
    assert!(!file.is_empty());
    assert_eq!(file.claims(), []);
    let bytes = file.to_bytes_bounded(&bounds).unwrap();
    assert_eq!(
        EntityFile::parse(file.element(), &bytes, &bounds).unwrap(),
        file
    );
}

#[test]
fn persistent_classification_is_derived_from_values_and_exact_record_admission() {
    use ClaimState::{Absent, Active, Retracted};
    use MergeSubjectDisposition::{CleanChangeLost, HandEdit, Open, SideTakenUnconfirmed};
    let expected = merge_record(0x1000, vec![]).identity().unwrap();
    let bounds = ResourceBounds::default();
    for (parents, committed, expected_record, has_record, disposition) in [
        (vec![Absent], Retracted, Some(expected), false, Open),
        (
            vec![Absent, Retracted],
            Absent,
            Some(expected),
            false,
            SideTakenUnconfirmed,
        ),
        (vec![Active], Active, None, false, CleanChangeLost),
        (
            vec![Absent, Retracted],
            Active,
            Some(expected),
            false,
            HandEdit,
        ),
        (
            vec![Absent, Retracted],
            Absent,
            Some(expected),
            true,
            HandEdit,
        ),
    ] {
        let record = record(
            claim_evidence(parents, committed, expected_record, has_record),
            vec![merge_provenance('c')],
        )
        .unwrap();
        let MergeEvidence::ClaimEvaluation { comparison, .. } = record.evidence() else {
            panic!("wrong subject")
        };
        assert_eq!(comparison.disposition(), disposition);
        assert_eq!(*comparison.committed(), committed);
        assert_eq!(comparison.recomputed_record(), expected_record);
        assert_eq!(comparison.has_recomputed_record(), has_record);
        let bytes = record.to_bytes_bounded(&bounds).unwrap();
        assert_eq!(MergeRecord::parse(&bytes, &bounds).unwrap(), record);
        assert_eq!(
            serde_json::from_slice::<MergeRecord>(&bytes).unwrap(),
            record
        );
        let value: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert!(value["merge"]["comparison"].get("disposition").is_none());
    }
}

#[test]
fn parent_value_order_and_provenance_do_not_change_semantic_identity() {
    use ClaimState::{Absent, Retracted};
    let expected = merge_record(0x1000, vec![]).identity().unwrap();
    let first = record(
        claim_evidence(vec![Absent, Retracted], Absent, Some(expected), false),
        vec![merge_provenance('c')],
    )
    .unwrap();
    let mut origin = serde_json::to_value(merge_provenance('d')).unwrap();
    origin["recompute_version"] = serde_json::json!("0.0.22");
    origin["parents"].as_array_mut().unwrap().reverse();
    let revised: MergeProvenance = serde_json::from_value(origin).unwrap();
    let second = record(
        claim_evidence(
            vec![Retracted, Absent, Retracted],
            Absent,
            Some(expected),
            false,
        ),
        vec![revised.clone()],
    )
    .unwrap();
    assert_eq!(first.identity().unwrap(), second.identity().unwrap());
    assert_eq!(first.evidence(), second.evidence());
    let bounds = ResourceBounds::default();
    let combined = first.union_provenance(&second, &bounds).unwrap();
    assert_eq!(combined.provenance().len(), 2);
    assert!(combined.provenance().contains(&revised));
    assert_eq!(combined, second.union_provenance(&first, &bounds).unwrap());
    assert_eq!(combined.identity().unwrap(), first.identity().unwrap());
    assert_eq!(
        MergeRecord::parse(&combined.to_bytes_bounded(&bounds).unwrap(), &bounds).unwrap(),
        combined
    );
    let value = serde_json::to_value(&combined).unwrap();
    let versions: std::collections::BTreeSet<_> = value["provenance"]
        .as_array()
        .unwrap()
        .iter()
        .map(|origin| origin["recompute_version"].as_str().unwrap())
        .collect();
    assert_eq!(versions, ["0.0.21", "0.0.22"].into_iter().collect());
}

#[test]
fn invalid_comparison_relationships_and_non_findings_are_refused_typed() {
    use ClaimState::{Absent, Retracted};
    let expected = merge_record(0x1000, vec![]).identity().unwrap();
    assert!(matches!(
        record(
            claim_evidence(vec![], Absent, None, false),
            vec![merge_provenance('c')]
        ),
        Err(MergeRecordError::EvaluationParentsAbsent)
    ));
    assert!(matches!(
        record(
            claim_evidence(vec![Absent], Absent, None, true),
            vec![merge_provenance('c')]
        ),
        Err(MergeRecordError::EvaluationRecordWithoutContest)
    ));
    for (has_record, identity, disposition) in [
        (false, None, MergeSubjectDisposition::Clean),
        (
            true,
            Some(expected),
            MergeSubjectDisposition::DeferredToRecord,
        ),
    ] {
        assert!(
            matches!(record(claim_evidence(vec![Absent, Retracted], Retracted, identity, has_record), vec![merge_provenance('c')]),
            Err(MergeRecordError::EvaluationNotFinding { disposition: actual }) if actual == disposition)
        );
    }
    let valid = record(
        claim_evidence(vec![Absent, Retracted], Absent, Some(expected), false),
        vec![merge_provenance('c')],
    )
    .unwrap();
    let mut value = serde_json::to_value(valid).unwrap();
    value["merge"]["comparison"]["parents"] = serde_json::json!([]);
    assert!(matches!(
        MergeRecord::parse(&encode_record(&value).unwrap(), &ResourceBounds::default()),
        Err(MergeRecordError::EvaluationParentsAbsent)
    ));
    assert!(serde_json::from_value::<MergeRecord>(value.clone()).is_err());
    value["merge"]["comparison"]["parents"] = serde_json::json!([Absent, Retracted]);
    value["merge"]["comparison"]["disposition"] = serde_json::json!("clean");
    assert!(matches!(
        MergeRecord::parse(&encode_record(&value).unwrap(), &ResourceBounds::default()),
        Err(MergeRecordError::Record(RecordError::Malformed(_)))
    ));
}

#[test]
fn evaluation_provenance_is_required_and_retains_actual_merge_arity() {
    let expected = merge_record(0x1000, vec![]).identity().unwrap();
    let evidence = claim_evidence(
        vec![ClaimState::Absent, ClaimState::Retracted],
        ClaimState::Absent,
        Some(expected),
        false,
    );
    assert!(matches!(
        record(evidence.clone(), vec![]),
        Err(MergeRecordError::EvaluationProvenanceAbsent)
    ));
    for count in [0, 1] {
        let mut value = serde_json::to_value(merge_provenance('c')).unwrap();
        value["parents"].as_array_mut().unwrap().truncate(count);
        let origin = serde_json::from_value(value).unwrap();
        assert!(
            matches!(record(evidence.clone(), vec![origin]), Err(MergeRecordError::EvaluationParentCount { count: actual }) if actual == count)
        );
    }
    let original = record(evidence, vec![merge_provenance('c')]).unwrap();
    let mut value = serde_json::to_value(original).unwrap();
    value.as_object_mut().unwrap().remove("provenance");
    assert!(matches!(
        MergeRecord::parse(&encode_record(&value).unwrap(), &ResourceBounds::default()),
        Err(MergeRecordError::EvaluationProvenanceAbsent)
    ));
    assert!(serde_json::from_value::<MergeRecord>(value).is_err());
}

#[test]
fn carried_evaluation_evidence_never_becomes_a_new_driver_contest() {
    let bounds = ResourceBounds::default();
    let expected = merge_record(0x1000, vec![]).identity().unwrap();
    let evidence = claim_evidence(
        vec![ClaimState::Absent, ClaimState::Retracted],
        ClaimState::Absent,
        Some(expected),
        false,
    );
    let first = record(evidence.clone(), vec![merge_provenance('c')]).unwrap();
    let second = record(evidence, vec![merge_provenance('d')]).unwrap();
    let file = |record| {
        EntityFile::builder()
            .element(element(0x1000))
            .claims([])
            .records(vec![record])
            .build()
            .unwrap()
    };
    let left = file(first.clone());
    let right = file(second.clone());
    let merged = FileMerge::merge(
        &left.path().relative_path(),
        b"",
        &left.to_bytes().unwrap(),
        &right.to_bytes().unwrap(),
        &bounds,
    )
    .unwrap();
    assert!(!merged.conflicted());
    assert_eq!(merged.new_records(), []);
    assert!(merged.recomputed_record_ids().is_empty());
    let expected = first.union_provenance(&second, &bounds).unwrap();
    assert_eq!(merged.carried_records(), std::slice::from_ref(&expected));
    let parsed = EntityFile::parse(left.element(), merged.bytes(), &bounds).unwrap();
    assert_eq!(parsed.claims(), []);
    assert_eq!(parsed.records(), [expected]);
}

#[test]
fn evaluated_claim_carriers_reviews_and_complete_record_admission_remain_checked() {
    use std::error::Error;
    let bounds = ResourceBounds::default();
    let expected = merge_record(0x1000, vec![]).identity().unwrap();
    let record = record(
        claim_evidence(
            vec![ClaimState::Absent, ClaimState::Retracted],
            ClaimState::Absent,
            Some(expected),
            false,
        ),
        vec![merge_provenance('c')],
    )
    .unwrap();
    assert!(matches!(
        ManifestMergeRecords::new(vec![record.clone()]),
        Err(ManifestMergeRecordsError::EntitySubject { .. })
    ));
    assert!(matches!(
        EntityFile::builder()
            .element(element(0x2000))
            .claims([])
            .records(vec![record.clone()])
            .build(),
        Err(EntityFileError::ForeignMergeRecord { .. })
    ));
    for state in [
        ClaimState::Absent,
        ClaimState::Active,
        ClaimState::Retracted,
    ] {
        let review = merge_review(
            record.clone(),
            "reviewer",
            Some(MergeResolution::Claim { state }),
        )
        .unwrap();
        assert_eq!(
            MergeReview::parse(&review.to_bytes_bounded(&bounds).unwrap(), &bounds).unwrap(),
            review
        );
    }
    assert!(matches!(
        merge_review(
            record.clone(),
            "reviewer",
            Some(MergeResolution::Input { present: true })
        ),
        Err(MergeReviewError::ResolutionKind {
            expected: MergeSubjectKind::Claim,
            found: MergeSubjectKind::Input
        })
    ));
    let bytes = record.to_bytes_bounded(&bounds).unwrap();
    let attempted = u64::try_from(bytes.len()).unwrap();
    let restricted = ResourceBounds::builder()
        .project_record_size_bytes(attempted - 1)
        .build();
    for error in [
        record.to_bytes_bounded(&restricted).unwrap_err(),
        MergeRecord::parse(&bytes, &restricted).unwrap_err(),
    ] {
        assert!(
            matches!(error, MergeRecordError::Bound(ResourceBoundError::LimitReached { bound: ResourceBound::ProjectRecordSize, limit, attempted: actual }) if limit == attempted - 1 && actual == attempted)
        );
        assert!(error.source().unwrap().is::<ResourceBoundError>());
    }
    let exact = ResourceBounds::builder()
        .project_record_size_bytes(attempted)
        .build();
    assert_eq!(MergeRecord::parse(&bytes, &exact).unwrap(), record);
}

#[test]
fn every_stored_selection_position_must_belong_to_the_subject_namespace() {
    use crate::common::selected_analysis;
    let original = selected_analysis(b"subject namespace", "base");
    let first = selected_analysis(b"subject namespace", "first");
    let second = selected_analysis(b"subject namespace", "second");
    let foreign = selected_analysis(b"foreign namespace", "other");
    let expected = record(
        MergeEvidence::SelectedAnalysis {
            namespace: original.namespace,
            base: Some(Box::new(original.clone())),
            values: vec![Some(first.clone()), Some(second.clone())],
        },
        vec![],
    )
    .unwrap()
    .identity()
    .unwrap();
    for position in 0..5 {
        let mut base = Some(Box::new(original.clone()));
        let mut parents = vec![Some(first.clone()), Some(second.clone())];
        let mut recomputed = None;
        let mut committed = Some(first.clone());
        if position == 0 {
            base = Some(Box::new(foreign.clone()));
        } else if position == 1 {
            parents[0] = Some(foreign.clone());
        } else if position == 2 {
            parents[1] = Some(foreign.clone());
        } else if position == 3 {
            recomputed = Some(foreign.clone());
        } else {
            committed = Some(foreign.clone());
        }
        let evidence = MergeEvidence::SelectedAnalysisEvaluation {
            namespace: original.namespace,
            base,
            comparison: Box::new(
                MergeValueEvidence::builder()
                    .parents(parents)
                    .recomputed(recomputed)
                    .committed(committed)
                    .recomputed_record(expected)
                    .build(),
            ),
        };
        assert!(matches!(record(evidence, vec![merge_provenance('c')]),
            Err(MergeRecordError::SelectionNamespace { expected, found })
                if expected == original.namespace && found == foreign.namespace));
    }
}

#[test]
fn input_membership_cannot_claim_a_driver_contest() {
    let expected = merge_record(0x1000, vec![]).identity().unwrap();
    let evidence = MergeEvidence::InputEvaluation {
        input: precision_binary_model::InputIdentity::of_content(b"input"),
        base: false,
        comparison: Box::new(
            MergeValueEvidence::builder()
                .parents(vec![false, true])
                .recomputed(true)
                .committed(false)
                .recomputed_record(expected)
                .build(),
        ),
    };
    assert!(matches!(
        record(evidence, vec![merge_provenance('c')]),
        Err(MergeRecordError::InputEvaluationContested)
    ));
}

#[test]
fn distinct_parent_values_cannot_outnumber_the_original_merge_parents() {
    let expected = merge_record(0x1000, vec![]).identity().unwrap();
    let evidence = claim_evidence(
        vec![
            ClaimState::Absent,
            ClaimState::Active,
            ClaimState::Retracted,
        ],
        ClaimState::Absent,
        Some(expected),
        false,
    );
    assert!(matches!(
        record(evidence.clone(), vec![merge_provenance('c')]),
        Err(MergeRecordError::EvaluationParentValuesCount {
            values: 3,
            parents: 2
        })
    ));
    let mut value = serde_json::to_value(merge_provenance('c')).unwrap();
    value["parents"]
        .as_array_mut()
        .unwrap()
        .push(serde_json::json!("d".repeat(40)));
    let origin = serde_json::from_value(value).unwrap();
    record(evidence, vec![origin]).unwrap();
}
