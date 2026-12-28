use precision_claims::Policy;
use precision_project_format::{
    ClaimState, MergeEvidence, MergeRecord, MergeRecordError, MergeRecordId, RecordError,
    encode_record,
};
use precision_resource_bounds::{ResourceBound, ResourceBoundError, ResourceBounds};

use crate::common::{
    divergent_policy, element, merge_provenance as provenance, merge_record as record,
    numbered_claim, selected_analysis,
};

#[test]
fn record_identity_excludes_provenance_but_keeps_the_exact_subject_and_values() {
    let original = record(0x1000, vec![]);
    let attributed = record(0x1000, vec![provenance('c')]);
    assert_eq!(original.identity().unwrap(), attributed.identity().unwrap());
    assert_ne!(
        original.identity().unwrap(),
        record(0x2000, vec![]).identity().unwrap()
    );
    let changed = MergeRecord::builder()
        .merge(MergeEvidence::ClaimDeletion {
            element: element(0x1000),
            claim: numbered_claim(0x1000, 0).id(),
            base: ClaimState::Retracted,
            kept: ClaimState::Active,
        })
        .bounds(&ResourceBounds::default())
        .build()
        .unwrap();
    assert_ne!(original.identity().unwrap(), changed.identity().unwrap());
    assert_eq!(original.provenance(), []);
    assert_eq!(attributed.evidence(), original.evidence());
}

#[test]
fn record_union_is_symmetric_exact_and_bounded_as_a_complete_record() {
    let left = record(0x1000, vec![provenance('c')]);
    let right = record(0x1000, vec![provenance('d')]);
    let bounds = ResourceBounds::default();
    let union = left.union_provenance(&right, &bounds).unwrap();
    assert_eq!(union.provenance().len(), 2);
    assert_eq!(union, right.union_provenance(&left, &bounds).unwrap());
    assert_eq!(union.identity().unwrap(), left.identity().unwrap());
    let exact = ResourceBounds::builder()
        .project_record_size_bytes(left.to_bytes_bounded(&bounds).unwrap().len() as u64)
        .build();
    assert!(matches!(
        left.union_provenance(&right, &exact),
        Err(MergeRecordError::Bound(ResourceBoundError::LimitReached {
            bound: ResourceBound::ProjectRecordSize,
            ..
        }))
    ));
    assert!(matches!(
        left.union_provenance(&record(0x2000, vec![]), &bounds),
        Err(MergeRecordError::EvidenceMismatch { .. })
    ));
}

#[test]
fn exact_record_bytes_round_trip_and_size_is_checked_before_decoding() {
    let original = record(
        0x1000,
        vec![provenance('d'), provenance('c'), provenance('c')],
    );
    let bytes = original
        .to_bytes_bounded(&ResourceBounds::default())
        .unwrap();
    let exact = ResourceBounds::builder()
        .project_record_size_bytes(bytes.len() as u64)
        .build();
    let parsed = MergeRecord::parse(&bytes, &exact).unwrap();
    assert_eq!(parsed, original);
    assert_eq!(parsed.to_bytes_bounded(&exact).unwrap(), bytes);
    assert_eq!(parsed.provenance().len(), 2);
    let too_small = ResourceBounds::builder()
        .project_record_size_bytes(bytes.len() as u64 - 1)
        .build();
    for refused in [
        parsed.to_bytes_bounded(&too_small),
        MergeRecord::parse(&bytes, &too_small).map(|_| vec![]),
    ] {
        assert!(matches!(
            refused,
            Err(MergeRecordError::Bound(ResourceBoundError::LimitReached {
                bound: ResourceBound::ProjectRecordSize,
                ..
            }))
        ));
    }
    let zero = ResourceBounds::builder()
        .project_record_size_bytes(0)
        .build();
    assert!(matches!(
        MergeRecord::parse(b"{", &zero),
        Err(MergeRecordError::Bound(_))
    ));
}

#[test]
fn record_decoder_rejects_unknown_fields_and_noncanonical_provenance_order() {
    let record = record(0x1000, vec![provenance('c'), provenance('d')]);
    let mut value = serde_json::to_value(&record).unwrap();
    value["provenance"].as_array_mut().unwrap().reverse();
    let bounds = ResourceBounds::default();
    assert!(matches!(
        MergeRecord::parse(&encode_record(&value).unwrap(), &bounds),
        Err(MergeRecordError::Record(RecordError::NotCanonical))
    ));
    let mut value = serde_json::to_value(&record).unwrap();
    value["unknown"] = serde_json::json!(true);
    assert!(matches!(
        MergeRecord::parse(&encode_record(&value).unwrap(), &bounds),
        Err(MergeRecordError::Record(RecordError::Malformed(_)))
    ));
}

#[test]
fn semantically_invalid_claim_records_are_refused_with_the_exact_cause() {
    let bounds = ResourceBounds::default();
    for (base, kept) in [
        (ClaimState::Absent, ClaimState::Active),
        (ClaimState::Active, ClaimState::Absent),
        (ClaimState::Active, ClaimState::Active),
    ] {
        let mut value = serde_json::to_value(record(0x1000, vec![])).unwrap();
        value["merge"]["base"] = serde_json::to_value(base).unwrap();
        value["merge"]["kept"] = serde_json::to_value(kept).unwrap();
        let error = MergeRecord::parse(&encode_record(&value).unwrap(), &bounds).unwrap_err();
        assert!(matches!(
            (base, kept, error),
            (
                ClaimState::Absent,
                ClaimState::Active,
                MergeRecordError::ClaimBaseAbsent
            ) | (
                ClaimState::Active,
                ClaimState::Absent,
                MergeRecordError::ClaimKeptAbsent
            ) | (
                ClaimState::Active,
                ClaimState::Active,
                MergeRecordError::ClaimUnchanged {
                    state: ClaimState::Active
                }
            )
        ));
    }
}

#[test]
fn contested_policies_retain_all_values_in_side_free_canonical_order() {
    let base = Policy::default();
    let first = divergent_policy(1);
    let second = divergent_policy(2);
    let build = |values| {
        MergeRecord::builder()
            .merge(MergeEvidence::Policy {
                base: Some(Box::new(base.clone())),
                kept: Box::new(base.clone()),
                values,
            })
            .bounds(&ResourceBounds::default())
            .build()
            .unwrap()
    };
    let left = build(vec![first.clone(), second.clone(), first.clone()]);
    let right = build(vec![second, first]);
    assert_eq!(left, right);
    assert_eq!(left.identity().unwrap(), right.identity().unwrap());
    let bytes = left.to_bytes_bounded(&ResourceBounds::default()).unwrap();
    assert_eq!(
        MergeRecord::parse(&bytes, &ResourceBounds::default()).unwrap(),
        left
    );
    assert!(matches!(
        MergeRecord::builder()
            .merge(MergeEvidence::Policy {
                base: Some(Box::new(base)),
                kept: Box::new(divergent_policy(1)),
                values: vec![divergent_policy(1), divergent_policy(2)],
            })
            .bounds(&ResourceBounds::default())
            .build(),
        Err(MergeRecordError::PolicyKeptValue { .. })
    ));
}

#[test]
fn record_identifiers_use_the_checked_shared_digest_grammar() {
    use std::error::Error;
    let id = record(0x1000, vec![]).identity().unwrap();
    let text = id.to_string();
    assert_eq!(text.len(), 64);
    assert_eq!(text.parse::<MergeRecordId>().unwrap(), id);
    assert_eq!(
        serde_json::from_str::<MergeRecordId>(&serde_json::to_string(&id).unwrap()).unwrap(),
        id
    );
    for invalid in [
        String::new(),
        "a".repeat(63),
        "A".repeat(64),
        "g".repeat(64),
    ] {
        assert!(
            invalid
                .parse::<MergeRecordId>()
                .unwrap_err()
                .source()
                .is_some()
        );
    }
}

#[test]
fn contested_selections_keep_absence_and_exact_values_without_crossing_namespaces() {
    let original = selected_analysis(b"shared namespace", "original user");
    let mut changed = original.clone();
    changed.request.minimum_string_characters += 1;
    let bounds = ResourceBounds::default();
    let build = |values| {
        MergeRecord::builder()
            .merge(MergeEvidence::SelectedAnalysis {
                namespace: original.namespace,
                base: Some(Box::new(original.clone())),
                values,
            })
            .bounds(&bounds)
            .build()
    };
    let left = build(vec![None, Some(changed.clone())]).unwrap();
    let right = build(vec![Some(changed), None, None]).unwrap();
    assert_eq!(left, right);
    assert_eq!(left.identity().unwrap(), right.identity().unwrap());
    let bytes = left.to_bytes_bounded(&bounds).unwrap();
    assert_eq!(MergeRecord::parse(&bytes, &bounds).unwrap(), left);
    let foreign = selected_analysis(b"other namespace", "other user");
    let namespace = foreign.namespace;
    assert!(matches!(build(vec![None, Some(foreign)]),
        Err(MergeRecordError::SelectionNamespace { expected, found }) if expected == original.namespace && found == namespace));
    assert!(matches!(
        build(vec![None, None]),
        Err(MergeRecordError::SelectionAlternatives { count: 1 })
    ));
}

#[test]
fn policy_alternatives_require_a_real_divergence_and_a_symmetric_default_without_base() {
    let bounds = ResourceBounds::default();
    assert!(matches!(
        MergeRecord::builder()
            .merge(MergeEvidence::Policy {
                base: None,
                kept: Box::new(Policy::default()),
                values: vec![Policy::default(), Policy::default()],
            })
            .bounds(&bounds)
            .build(),
        Err(MergeRecordError::PolicyAlternatives { count: 1 })
    ));
    let record = MergeRecord::builder()
        .merge(MergeEvidence::Policy {
            base: None,
            kept: Box::new(Policy::default()),
            values: vec![divergent_policy(1), divergent_policy(2)],
        })
        .bounds(&bounds)
        .build()
        .unwrap();
    let bytes = record.to_bytes_bounded(&bounds).unwrap();
    assert_eq!(MergeRecord::parse(&bytes, &bounds).unwrap(), record);
}
