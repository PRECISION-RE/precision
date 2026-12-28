use precision_attribution::TrackingLevel;
use precision_claims::{ConflictAcknowledgement, Policy};
use precision_project_format::{
    ClaimState, MergeEvidence, MergeRecord, MergeRecordError, MergeResolution, MergeReview,
    MergeReviewError, MergeReviewFile, MergeReviewFileError, MergeSubjectKind, RecordError,
    decode_record, encode_record,
};
use precision_resource_bounds::{ResourceBound, ResourceBoundError, ResourceBounds};

use crate::common::{
    divergent_policy, merge_provenance, merge_record, merge_review, review_attribution,
    selected_analysis,
};

fn review(
    record: MergeRecord,
    resolution: Option<MergeResolution>,
) -> Result<MergeReview, MergeReviewError> {
    merge_review(record, "original reviewer", resolution)
}

#[test]
fn an_acknowledgement_retains_the_complete_merge_and_original_reviewer() {
    let record = merge_record(0x1000, vec![merge_provenance('c')]);
    let attribution = review_attribution("original reviewer");
    let bounds = ResourceBounds::default();
    for level in [
        TrackingLevel::Complete,
        TrackingLevel::Reduced,
        TrackingLevel::Minimal,
    ] {
        let reviewed_by = level.project(&attribution);
        let review = MergeReview::builder()
            .record(record.clone())
            .reviewed_by(reviewed_by.clone())
            .bounds(&bounds)
            .build()
            .unwrap();
        assert_eq!(review.record(), &record);
        assert_eq!(review.record_id().unwrap(), record.identity().unwrap());
        assert_eq!(review.reviewed_by(), &reviewed_by);
        assert_eq!(review.resolution(), None);
        let bytes = review.to_bytes_bounded(&bounds).unwrap();
        assert!(bytes.starts_with(br#"{"merge_review":{"#));
        assert_eq!(MergeReview::parse(&bytes, &bounds).unwrap(), review);
        assert_eq!(
            serde_json::from_slice::<MergeReview>(&bytes).unwrap(),
            review
        );
        assert!(matches!(
            MergeReview::parse(b"{}", &bounds),
            Err(MergeReviewError::Record(_))
        ));
    }
}

#[test]
fn claim_resolutions_keep_each_exact_state_and_reject_another_subject_kind() {
    let record = merge_record(0x1000, vec![]);
    assert_eq!(record.evidence().subject_kind(), MergeSubjectKind::Claim);
    for state in [
        ClaimState::Active,
        ClaimState::Retracted,
        ClaimState::Absent,
    ] {
        let action = MergeResolution::Claim { state };
        assert_eq!(action.subject_kind(), MergeSubjectKind::Claim);
        let reviewed = review(record.clone(), Some(action.clone())).unwrap();
        assert_eq!(reviewed.resolution(), Some(&action));
        let bytes = reviewed
            .to_bytes_bounded(&ResourceBounds::default())
            .unwrap();
        assert_eq!(
            MergeReview::parse(&bytes, &ResourceBounds::default()).unwrap(),
            reviewed
        );
    }
    assert!(matches!(
        review(
            record,
            Some(MergeResolution::Policy {
                value: Box::new(Policy::default())
            })
        ),
        Err(MergeReviewError::ResolutionKind {
            expected: MergeSubjectKind::Claim,
            found: MergeSubjectKind::Policy
        })
    ));
}

#[test]
fn policy_choices_are_limited_to_the_reviewed_base_and_alternatives() {
    let record = MergeRecord::builder()
        .merge(MergeEvidence::Policy {
            base: Some(Box::new(Policy::default())),
            kept: Box::new(Policy::default()),
            values: vec![divergent_policy(1), divergent_policy(2)],
        })
        .bounds(&ResourceBounds::default())
        .build()
        .unwrap();
    assert_eq!(record.evidence().subject_kind(), MergeSubjectKind::Policy);
    for value in [Policy::default(), divergent_policy(1), divergent_policy(2)] {
        let action = MergeResolution::Policy {
            value: Box::new(value),
        };
        assert_eq!(action.subject_kind(), MergeSubjectKind::Policy);
        let reviewed = review(record.clone(), Some(action.clone())).unwrap();
        assert_eq!(reviewed.resolution(), Some(&action));
        let bytes = reviewed
            .to_bytes_bounded(&ResourceBounds::default())
            .unwrap();
        assert_eq!(
            MergeReview::parse(&bytes, &ResourceBounds::default()).unwrap(),
            reviewed
        );
    }
    let unknown = divergent_policy(3);
    assert!(
        matches!(review(record.clone(), Some(MergeResolution::Policy { value: Box::new(unknown.clone()) })), Err(MergeReviewError::PolicyValueNotRecorded { value }) if *value == unknown)
    );
    assert!(matches!(
        review(
            record,
            Some(MergeResolution::Claim {
                state: ClaimState::Absent
            })
        ),
        Err(MergeReviewError::ResolutionKind {
            expected: MergeSubjectKind::Policy,
            found: MergeSubjectKind::Claim
        })
    ));
}

#[test]
fn selected_recipe_choices_retain_exact_values_and_refuse_other_namespaces() {
    let original = selected_analysis(b"reviewed namespace", "first author");
    let mut changed = original.clone();
    changed.request.minimum_string_characters += 1;
    let mut other = changed.clone();
    other.request.minimum_string_characters += 1;
    let record = MergeRecord::builder()
        .merge(MergeEvidence::SelectedAnalysis {
            namespace: original.namespace,
            base: Some(Box::new(original.clone())),
            values: vec![Some(changed.clone()), Some(other.clone())],
        })
        .bounds(&ResourceBounds::default())
        .build()
        .unwrap();
    assert_eq!(
        record.evidence().subject_kind(),
        MergeSubjectKind::SelectedAnalysis
    );
    for value in [
        None,
        Some(Box::new(original.clone())),
        Some(Box::new(changed.clone())),
        Some(Box::new(other.clone())),
    ] {
        let action = MergeResolution::SelectedAnalysis { value };
        assert_eq!(action.subject_kind(), MergeSubjectKind::SelectedAnalysis);
        let reviewed = review(record.clone(), Some(action.clone())).unwrap();
        assert_eq!(reviewed.resolution(), Some(&action));
        let bytes = reviewed
            .to_bytes_bounded(&ResourceBounds::default())
            .unwrap();
        assert_eq!(
            MergeReview::parse(&bytes, &ResourceBounds::default()).unwrap(),
            reviewed
        );
    }
    let foreign = selected_analysis(b"foreign namespace", "other author");
    let namespace = foreign.namespace;
    assert!(
        matches!(review(record.clone(), Some(MergeResolution::SelectedAnalysis { value: Some(Box::new(foreign)) })), Err(MergeReviewError::SelectionNamespace { expected, found }) if expected == original.namespace && found == namespace)
    );
    other.request.minimum_string_characters += 1;
    assert!(
        matches!(review(record, Some(MergeResolution::SelectedAnalysis { value: Some(Box::new(other.clone())) })), Err(MergeReviewError::SelectionValueNotRecorded { namespace, value: Some(value) }) if namespace == original.namespace && *value == other)
    );
}

#[test]
fn canonical_parsing_and_serde_both_validate_applied_choices() {
    let acknowledged = review(merge_record(0x1000, vec![]), None).unwrap();
    let mut value = serde_json::to_value(&acknowledged).unwrap();
    value["merge_review"]["resolution"] = serde_json::to_value(MergeResolution::Policy {
        value: Box::new(Policy::default()),
    })
    .unwrap();
    let bytes = encode_record(&value).unwrap();
    assert!(matches!(
        MergeReview::parse(&bytes, &ResourceBounds::default()),
        Err(MergeReviewError::ResolutionKind {
            expected: MergeSubjectKind::Claim,
            found: MergeSubjectKind::Policy
        })
    ));
    assert!(serde_json::from_value::<MergeReview>(value).is_err());
}

#[test]
fn complete_review_budget_includes_reviewer_and_action_before_decoding() {
    use std::error::Error;
    let record = merge_record(0x1000, vec![merge_provenance('c')]);
    let record_bytes = record.to_bytes_bounded(&ResourceBounds::default()).unwrap();
    let reviewed = review(
        record.clone(),
        Some(MergeResolution::Claim {
            state: ClaimState::Absent,
        }),
    )
    .unwrap();
    let bytes = reviewed
        .to_bytes_bounded(&ResourceBounds::default())
        .unwrap();
    assert!(bytes.len() > record_bytes.len());
    let limited = ResourceBounds::builder()
        .project_record_size_bytes(u64::try_from(record_bytes.len()).unwrap())
        .build();
    let error = reviewed.to_bytes_bounded(&limited).unwrap_err();
    assert!(matches!(
        error,
        MergeReviewError::Bound(ResourceBoundError::LimitReached {
            bound: ResourceBound::ProjectRecordSize,
            ..
        })
    ));
    assert!(error.source().unwrap().is::<ResourceBoundError>());
    assert!(matches!(
        MergeReview::builder()
            .record(record)
            .reviewed_by(reviewed.reviewed_by().clone())
            .bounds(&limited)
            .build(),
        Err(MergeReviewError::Bound(_))
    ));
    let exact = ResourceBounds::builder()
        .project_record_size_bytes(u64::try_from(bytes.len()).unwrap())
        .build();
    assert_eq!(MergeReview::parse(&bytes, &exact).unwrap(), reviewed);
    let tiny = ResourceBounds::builder()
        .project_record_size_bytes(1)
        .build();
    assert!(matches!(
        MergeReview::parse(b"malformed input", &tiny),
        Err(MergeReviewError::Bound(_))
    ));
}

#[test]
fn every_review_shape_is_strict_and_cannot_become_an_arbitration_acknowledgement() {
    let reviewed = review(
        merge_record(0x1000, vec![]),
        Some(MergeResolution::Claim {
            state: ClaimState::Absent,
        }),
    )
    .unwrap();
    let value = serde_json::to_value(&reviewed).unwrap();
    for pointer in ["", "/merge_review", "/merge_review/resolution"] {
        let mut changed = value.clone();
        changed
            .pointer_mut(pointer)
            .unwrap()
            .as_object_mut()
            .unwrap()
            .insert("unexpected".into(), serde_json::json!(true));
        assert!(matches!(
            MergeReview::parse(
                &encode_record(&changed).unwrap(),
                &ResourceBounds::default()
            ),
            Err(MergeReviewError::Record(RecordError::Malformed(_)))
        ));
    }
    let bytes = reviewed
        .to_bytes_bounded(&ResourceBounds::default())
        .unwrap();
    assert!(matches!(
        decode_record::<ConflictAcknowledgement>(&bytes),
        Err(RecordError::Malformed(_))
    ));
    let mut noncanonical = vec![b' '];
    noncanonical.extend_from_slice(&bytes);
    assert!(matches!(
        MergeReview::parse(&noncanonical, &ResourceBounds::default()),
        Err(MergeReviewError::Record(RecordError::NotCanonical))
    ));
    let noncanonical = serde_json::to_vec_pretty(&reviewed).unwrap();
    assert!(matches!(
        MergeReview::parse(&noncanonical, &ResourceBounds::default()),
        Err(MergeReviewError::Evidence(MergeRecordError::Record(
            RecordError::NotCanonical
        )))
    ));
}

#[test]
fn reviewers_and_provenance_do_not_change_the_reviewed_conflict_identity() {
    let record = merge_record(0x1000, vec![]);
    let attributed = merge_record(0x1000, vec![merge_provenance('d')]);
    let first = review(record, None).unwrap();
    let second = MergeReview::builder()
        .record(attributed)
        .reviewed_by(TrackingLevel::Complete.project(&review_attribution("second reviewer")))
        .bounds(&ResourceBounds::default())
        .build()
        .unwrap();
    assert_eq!(first.record_id().unwrap(), second.record_id().unwrap());
    assert_ne!(first, second);
    assert_ne!(
        first.to_bytes_bounded(&ResourceBounds::default()).unwrap(),
        second.to_bytes_bounded(&ResourceBounds::default()).unwrap()
    );
}

#[test]
fn invalid_nested_evidence_keeps_its_original_cause_through_review_and_file_parsers() {
    use std::error::Error;

    let record = merge_record(0x1000, vec![]);
    let identity = record.identity().unwrap();
    let reviewed = review(record, None).unwrap();
    let mut value = serde_json::to_value(reviewed).unwrap();
    value["merge_review"]["record"]["merge"]["base"] = serde_json::json!("absent");
    let mut bytes = encode_record(&value).unwrap();
    let error = MergeReview::parse(&bytes, &ResourceBounds::default()).unwrap_err();
    assert!(matches!(
        error.source().unwrap().downcast_ref::<MergeRecordError>(),
        Some(MergeRecordError::ClaimBaseAbsent)
    ));
    bytes.push(b'\n');
    let error = MergeReviewFile::parse(identity, &bytes, &ResourceBounds::default()).unwrap_err();
    assert!(matches!(
        &error,
        MergeReviewFileError::Review { line: 1, .. }
    ));
    let review = error.source().unwrap();
    assert!(review.is::<MergeReviewError>());
    assert!(matches!(
        review.source().unwrap().downcast_ref::<MergeRecordError>(),
        Some(MergeRecordError::ClaimBaseAbsent)
    ));
}
