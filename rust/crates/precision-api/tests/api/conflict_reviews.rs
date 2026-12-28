use crate::support::{Harness, human, llm, mapping_claim, survives};
use connectrpc::ErrorCode;
use precision_api::{ClaimMapping, ConflictInputMapping, RawCall};
use precision_attribution::TrackingLevel;
use precision_binary_model::{
    BitCount, FileOffset, InputIdentity, StageAddress, StageRange, VirtualAddress,
};
use precision_claims::{
    Claim, Combiner, DataTypeAssertion, Element, FactKey, FactValue, FunctionBody, KindPolicy,
    OverrideTarget, SourceClass,
};
use precision_contract::precision::annotation::v1 as wire;
use precision_journal::{ClaimEdit, EntityEdit, Sequence};
use precision_operations::OperationsConfig;
use precision_resource_bounds::ResourceBounds;
use precision_types::{FieldIndex, TypeId};
use serde_json::json;

const LIST: &str = "/precision.annotation.v1.AnnotationService/ListConflicts";
const ACK: &str = "/precision.annotation.v1.AnnotationService/AcknowledgeConflict";
fn target() -> Element {
    Element::Type {
        type_id: TypeId::from_digest([9; 32]),
    }
}
fn seeded(config: OperationsConfig) -> Harness {
    let harness = Harness::with_config(config);
    let claims = [8, 16].map(|bits| {
        mapping_claim(
            target(),
            FactValue::DataType {
                assertion: DataTypeAssertion::FieldSize {
                    index: FieldIndex::new(0),
                    bits: BitCount::new(bits),
                },
            },
            SourceClass::HumanDecision,
        )
    });
    harness
        .api
        .operations()
        .project()
        .append(
            TrackingLevel::Complete.project(&human("import", "operator")),
            vec![EntityEdit::new(
                target(),
                claims.into_iter().map(ClaimEdit::assert).collect(),
            )],
        )
        .unwrap()
        .continue_value()
        .expect("test operation completed");
    harness
}
fn request(current: &wire::ConflictEvidence) -> wire::AcknowledgeConflictRequest {
    wire::AcknowledgeConflictRequest {
        conflict_id: current.conflict.id.clone(),
        expected_revision: current.revision.clone(),
        ..Default::default()
    }
}
async fn list(harness: &Harness) -> wire::ListConflictsResponse {
    harness
        .annotation(&human("cli", "reader"))
        .list_conflicts(wire::ListConflictsRequest::default())
        .await
        .unwrap()
        .into_owned()
}

fn check_reviewer(review: &wire::ConflictReview, level: TrackingLevel) {
    let identity = serde_json::to_value(&*review.reviewed_by).unwrap();
    let key = match level {
        TrackingLevel::Complete => "complete",
        TrackingLevel::Reduced => "reduced",
        TrackingLevel::Minimal => "minimal",
    };
    assert_eq!(identity[key]["client"], "mcp");
    if level == TrackingLevel::Complete {
        assert_eq!(identity[key]["author"], "reviewer");
    } else {
        assert!(identity[key].get("author").is_none());
    }
}

fn check_attention_only(
    review: &wire::ConflictReview,
    current: &wire::ConflictEvidence,
    level: TrackingLevel,
) {
    assert!(!current.analysis.is_set());
    assert!(!review.evidence.analysis.is_set());
    assert_eq!(
        review.state,
        wire::ConflictReviewState::CONFLICT_REVIEW_STATE_CURRENT
    );
    assert_eq!(review.evidence.revision, current.revision);
    assert_eq!(review.evidence.claims, current.claims);
    assert_eq!(review.evidence.policy, current.policy);
    check_reviewer(review, level);
    assert!(!review.resolution.is_set());
    assert!(
        serde_json::to_value(review)
            .unwrap()
            .get("resolution")
            .is_none()
    );
}

/// Sequence of the last entry of the journal.
fn last_sequence(harness: &Harness) -> Sequence {
    harness
        .api
        .operations()
        .project()
        .journal()
        .last_sequence()
        .unwrap()
}

#[tokio::test]
async fn complete_review_queries_and_context_attribution_survive_both_codecs() {
    for level in [
        TrackingLevel::Complete,
        TrackingLevel::Reduced,
        TrackingLevel::Minimal,
    ] {
        let harness = seeded(OperationsConfig::builder().tracking_level(level).build());
        let before = last_sequence(&harness);
        let original = harness
            .api
            .operations()
            .claims(target())
            .unwrap()
            .continue_value()
            .expect("test operation completed");
        let response = list(&harness).await;
        survives(&response);
        assert_eq!(response.conflicts.len(), 1);
        assert_eq!(response.details.len(), 1);
        let current = &response.details[0].current;
        assert_eq!(current.conflict, response.conflicts[0].clone().into());
        assert_eq!(
            current.claims,
            original.iter().map(ClaimMapping::claim).collect::<Vec<_>>()
        );
        assert_eq!(
            current.conflict.status,
            wire::ConflictStatus::CONFLICT_STATUS_OPEN
        );
        assert_eq!(last_sequence(&harness), before);
        let json = RawCall::send(&harness.transport, &human("cli", "reader"), LIST, "{}")
            .await
            .unwrap();
        assert_eq!(
            serde_json::from_str::<wire::ListConflictsResponse>(&json).unwrap(),
            response
        );
        let decision = request(current);
        survives(&decision);
        let who = human("mcp", "reviewer");
        let receipt = harness
            .annotation(&who)
            .acknowledge_conflict(decision.clone())
            .await
            .unwrap()
            .into_owned();
        let repeated = RawCall::send(
            &harness.transport,
            &who,
            ACK,
            &serde_json::to_string(&decision).unwrap(),
        )
        .await
        .unwrap();
        assert_eq!(
            serde_json::from_str::<wire::AcknowledgeConflictResponse>(&repeated).unwrap(),
            receipt
        );
        let after = list(&harness).await;
        survives(&after);
        assert_eq!(
            after.conflicts[0].status,
            wire::ConflictStatus::CONFLICT_STATUS_ACKNOWLEDGED
        );
        let review = &after.details[0].reviews[0];
        check_attention_only(review, current, level);
        assert_eq!(
            harness
                .api
                .operations()
                .claims(target())
                .unwrap()
                .continue_value()
                .expect("test claims completed"),
            original
        );
        assert_eq!(last_sequence(&harness).get(), receipt.receipt.sequence);
    }
}

#[tokio::test]
async fn stale_and_absent_reviews_preserve_complete_historical_evidence() {
    let harness = seeded(OperationsConfig::builder().build());
    let who = human("cli", "reviewer");
    let first = list(&harness).await;
    let decision = request(&first.details[0].current);
    harness
        .annotation(&who)
        .acknowledge_conflict(decision.clone())
        .await
        .unwrap();
    let conflict = harness
        .api
        .operations()
        .conflict_details()
        .unwrap()
        .continue_value()
        .expect("test operation completed")
        .remove(0);
    use_unranked_policy(
        &harness,
        conflict.current().unwrap().evidence().conflict().fact(),
        &who,
    );
    let sequence = last_sequence(&harness);
    let changed = list(&harness).await;
    assert_eq!(changed.details[0].id, first.details[0].id);
    assert_ne!(
        changed.details[0].current.revision,
        first.details[0].current.revision
    );
    assert_eq!(
        changed.details[0].reviews[0].state,
        wire::ConflictReviewState::CONFLICT_REVIEW_STATE_SUPERSEDED
    );
    assert_eq!(
        changed.details[0].reviews[0].evidence.claims,
        first.details[0].current.claims
    );
    assert_eq!(
        changed.details[0].reviews[0].evidence.policy,
        first.details[0].current.policy
    );
    assert_eq!(
        harness
            .annotation(&who)
            .acknowledge_conflict(decision.clone())
            .await
            .unwrap_err()
            .code,
        ErrorCode::Aborted
    );
    assert_eq!(last_sequence(&harness), sequence);
    let claim = conflict.current().unwrap().evidence().claims()[0].id();
    harness
        .api
        .operations()
        .project()
        .append(
            TrackingLevel::Complete.project(&who),
            vec![EntityEdit::new(target(), vec![ClaimEdit::retract(claim)])],
        )
        .unwrap()
        .continue_value()
        .expect("test operation completed");
    let absent = list(&harness).await;
    assert_eq!(absent.conflicts.len(), 0);
    assert_eq!(absent.details.len(), 1);
    assert!(absent.details[0].current.is_unset());
    assert_eq!(
        absent.details[0].reviews[0].evidence.revision,
        decision.expected_revision
    );
    assert_eq!(
        harness
            .annotation(&who)
            .acknowledge_conflict(decision)
            .await
            .unwrap_err()
            .code,
        ErrorCode::NotFound
    );
    survives(&absent);
}

fn use_unranked_policy(
    harness: &Harness,
    fact: FactKey,
    who: &precision_attribution::AttributionRecord,
) {
    harness
        .api
        .operations()
        .override_arbitration_policy(
            OverrideTarget::Fact { fact },
            KindPolicy::builder()
                .combiner(Combiner::PickOne)
                .ranking(Vec::new())
                .build(),
            who,
        )
        .unwrap()
        .continue_value()
        .expect("test operation completed");
}

#[tokio::test]
async fn invalid_identifiers_missing_fields_and_llm_origin_never_mutate_the_journal() {
    let harness = seeded(
        OperationsConfig::builder()
            .tracking_level(TrackingLevel::Minimal)
            .build(),
    );
    let first = list(&harness).await;
    let valid = request(&first.details[0].current);
    let sequence = last_sequence(&harness);
    for body in [
        json!({}),
        json!({"conflictId": valid.conflict_id}),
        json!({"conflictId": valid.conflict_id, "expectedRevision": "AB".repeat(32)}),
        json!({"conflictId": "ab".repeat(31), "expectedRevision": valid.expected_revision}),
    ] {
        let error = RawCall::send(
            &harness.transport,
            &human("cli", "alice"),
            ACK,
            &body.to_string(),
        )
        .await
        .unwrap_err();
        assert_eq!(error.code(), "invalid_argument");
    }
    assert_eq!(
        harness
            .annotation(&llm("mcp", "reviewer", "exact-model"))
            .acknowledge_conflict(valid)
            .await
            .unwrap_err()
            .code,
        ErrorCode::PermissionDenied
    );
    assert_eq!(last_sequence(&harness), sequence);
    assert_eq!(list(&harness).await.details[0].reviews.len(), 0);
    for invalid in ["", "AB", "gg"] {
        let conflict = ConflictInputMapping::conflict(invalid).unwrap_err();
        let revision = ConflictInputMapping::revision(invalid).unwrap_err();
        assert_eq!(conflict.code, ErrorCode::InvalidArgument);
        assert_eq!(revision.code, ErrorCode::InvalidArgument);
        assert!(std::error::Error::source(&conflict).is_some());
        assert!(std::error::Error::source(&revision).is_some());
    }
}

#[tokio::test]
async fn cumulative_review_growth_has_a_distinct_resource_refusal() {
    let bounds = ResourceBounds::builder().project_record_count(2).build();
    let harness = seeded(OperationsConfig::builder().bounds(bounds).build());
    let first = list(&harness).await;
    let decision = request(&first.details[0].current);
    for author in ["alice", "bob"] {
        harness
            .annotation(&human("cli", author))
            .acknowledge_conflict(decision.clone())
            .await
            .unwrap();
    }
    let before = last_sequence(&harness);
    assert_eq!(
        harness
            .annotation(&human("cli", "carol"))
            .acknowledge_conflict(decision.clone())
            .await
            .unwrap_err()
            .code,
        ErrorCode::ResourceExhausted
    );
    assert_eq!(last_sequence(&harness), before);
    assert_eq!(list(&harness).await.details[0].reviews.len(), 2);
    assert_eq!(
        harness
            .annotation(&human("cli", "alice"))
            .acknowledge_conflict(decision)
            .await
            .unwrap()
            .into_owned()
            .receipt
            .sequence,
        before.get()
    );
}

#[tokio::test]
async fn structural_reviews_preserve_every_fact_and_both_image_stages_with_input_filtering() {
    for runtime in [false, true] {
        let harness = Harness::new();
        let who = human("cli", "reviewer");
        let input = InputIdentity::of_content(b"structural review image");
        harness
            .api
            .operations()
            .project()
            .add_input(input, TrackingLevel::Complete.project(&who))
            .unwrap()
            .continue_value()
            .expect("test operation completed");
        let claims: Vec<Claim> = [0x1000, 0x1008]
            .map(|address| {
                let start = if runtime {
                    StageAddress::RuntimeImage(VirtualAddress::new(address))
                } else {
                    StageAddress::FileImage(FileOffset::new(address))
                };
                mapping_claim(
                    Element::new(input, start),
                    FactValue::FunctionBoundaries {
                        body: FunctionBody::new(vec![StageRange::new(start, 16).unwrap()]).unwrap(),
                    },
                    SourceClass::HumanDecision,
                )
            })
            .into();
        harness
            .api
            .operations()
            .project()
            .append(
                TrackingLevel::Complete.project(&who),
                claims
                    .iter()
                    .map(|claim| {
                        EntityEdit::new(
                            claim.content().element(),
                            vec![ClaimEdit::assert(claim.clone())],
                        )
                    })
                    .collect(),
            )
            .unwrap()
            .continue_value()
            .expect("test operation completed");
        let response = list(&harness).await;
        assert_eq!(response.details.len(), 1);
        assert!(response.details[0].current.conflict.constraint.is_set());
        assert_eq!(response.details[0].current.claims.len(), 2);
        assert_ne!(
            response.details[0].current.claims[0].fact,
            response.details[0].current.claims[1].fact
        );
        let client = harness.annotation(&who);
        let filtered = client
            .list_conflicts(wire::ListConflictsRequest {
                input: Some(input.to_string()),
                ..Default::default()
            })
            .await
            .unwrap()
            .into_owned();
        assert_eq!(filtered, response);
        client
            .acknowledge_conflict(request(&response.details[0].current))
            .await
            .unwrap();
        let reviewed = list(&harness).await;
        assert_eq!(
            reviewed.details[0].reviews[0].evidence.claims,
            response.details[0].current.claims
        );
        survives(&reviewed);
        let other = client
            .list_conflicts(wire::ListConflictsRequest {
                input: Some(InputIdentity::of_content(b"other").to_string()),
                ..Default::default()
            })
            .await
            .unwrap()
            .into_owned();
        assert_eq!(other.details.len(), 0);
        assert_eq!(other.conflicts.len(), 0);
    }
}
