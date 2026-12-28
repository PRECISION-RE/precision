use crate::support::{Harness, human, llm, mapping_claim, survives};
use connectrpc::ErrorCode;
use precision_api::{ClaimMapping, ElementMapping, PolicyMapping, RawCall};
use precision_attribution::TrackingLevel;
use precision_claims::{
    Combiner, ConflictResolutionAction, Element, FactValue, KindPolicy, NameRole, SourceClass,
    SymbolName,
};
use precision_contract::precision::annotation::v1 as wire;
use precision_operations::{ConflictResolutionChoice, OperationsConfig};
use precision_types::TypeId;

fn names(harness: &Harness) -> Element {
    let element = Element::Type {
        type_id: TypeId::from_digest([21; 32]),
    };
    let claims = ["first", "second"].map(|name| {
        mapping_claim(
            element,
            FactValue::Name {
                name: SymbolName::new(name).unwrap(),
                role: NameRole::Primary,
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
            vec![precision_journal::EntityEdit::new(
                element,
                claims
                    .into_iter()
                    .map(precision_journal::ClaimEdit::assert)
                    .collect(),
            )],
        )
        .unwrap()
        .continue_value()
        .expect("test operation completed");
    element
}

#[tokio::test]
async fn historical_alias_actions_preserve_every_complete_record_and_tracking_level() {
    for level in [
        TrackingLevel::Complete,
        TrackingLevel::Reduced,
        TrackingLevel::Minimal,
    ] {
        let harness =
            Harness::with_config(OperationsConfig::builder().tracking_level(level).build());
        let element = names(&harness);
        let who = human("mcp", "reviewer");
        let details = harness
            .api
            .operations()
            .conflict_details()
            .unwrap()
            .continue_value()
            .expect("test operation completed")
            .remove(0);
        let current = details.current().unwrap();
        let claims = current
            .evidence()
            .claims()
            .iter()
            .map(precision_claims::Claim::id)
            .collect();
        harness
            .api
            .operations()
            .resolve_conflict(
                details.id(),
                current.revision(),
                ConflictResolutionChoice::KeepAliases { claims },
                &who,
            )
            .unwrap()
            .continue_value()
            .expect("test operation completed");
        let response = harness
            .annotation(&who)
            .list_conflicts(wire::ListConflictsRequest::default())
            .await
            .unwrap()
            .into_owned();
        survives(&response);
        assert_eq!(response.conflicts.len(), 0);
        assert_eq!(response.details.len(), 1);
        assert!(!response.details[0].current.is_set());
        let domain = harness
            .api
            .operations()
            .conflict_details()
            .unwrap()
            .continue_value()
            .expect("test operation completed");
        let original = domain[0].reviews()[0].acknowledgement();
        let Some(ConflictResolutionAction::Claims { claims }) = original.resolution() else {
            panic!("alias decisions retain the complete applied action");
        };
        let projected = response.details[0].reviews[0]
            .resolution
            .as_option()
            .unwrap();
        let Some(wire::conflict_resolution_action::Action::Claims(action)) = &projected.action
        else {
            panic!("historical actions expose typed causal claim records");
        };
        assert_eq!(
            action.claims,
            claims.iter().map(ClaimMapping::claim).collect::<Vec<_>>()
        );
        assert_eq!(action.claims.len(), 2);
        assert_eq!(
            harness
                .api
                .operations()
                .claims(element)
                .unwrap()
                .continue_value()
                .expect("test operation completed")
                .len(),
            4
        );
        assert_eq!(
            response.details[0].reviews[0].evidence.claims,
            original
                .claims()
                .iter()
                .map(ClaimMapping::claim)
                .collect::<Vec<_>>()
        );
    }
}

#[tokio::test]
async fn historical_policy_actions_retain_exact_target_and_original_decider() {
    let harness = Harness::new();
    names(&harness);
    let who = human("mcp", "reviewer");
    let details = harness
        .api
        .operations()
        .conflict_details()
        .unwrap()
        .continue_value()
        .expect("test operation completed")
        .remove(0);
    let current = details.current().unwrap();
    harness
        .api
        .operations()
        .resolve_conflict(
            details.id(),
            current.revision(),
            ConflictResolutionChoice::Policy {
                policy: KindPolicy::builder()
                    .combiner(Combiner::PrimaryWithAliases)
                    .ranking(Vec::new())
                    .build(),
            },
            &who,
        )
        .unwrap()
        .continue_value()
        .expect("test operation completed");
    let domain = harness
        .api
        .operations()
        .conflict_details()
        .unwrap()
        .continue_value()
        .expect("test operation completed");
    let original = domain[0].reviews()[0].acknowledgement();
    let Some(ConflictResolutionAction::Policy { decision }) = original.resolution() else {
        panic!("policy actions retain the targeted original decision");
    };
    let response = harness
        .annotation(&who)
        .list_conflicts(wire::ListConflictsRequest::default())
        .await
        .unwrap()
        .into_owned();
    survives(&response);
    let projected = response.details[0].reviews[0]
        .resolution
        .as_option()
        .unwrap();
    let Some(wire::conflict_resolution_action::Action::Policy(policy)) = &projected.action else {
        panic!("historical policy actions expose their original complete record");
    };
    assert_eq!(policy.as_ref(), &PolicyMapping::override_record(decision));
    assert!(response.details[0].current.is_set());
    assert_eq!(
        response.details[0].reviews[0].state,
        wire::ConflictReviewState::CONFLICT_REVIEW_STATE_SUPERSEDED
    );
}

const RESOLVE: &str = "/precision.annotation.v1.AnnotationService/ResolveConflict";

async fn current(harness: &Harness) -> wire::ConflictEvidence {
    harness
        .annotation(&human("cli", "reader"))
        .list_conflicts(wire::ListConflictsRequest::default())
        .await
        .unwrap()
        .into_owned()
        .details
        .remove(0)
        .current
        .into_option()
        .unwrap()
}

fn resolve_request(
    evidence: &wire::ConflictEvidence,
    action: serde_json::Value,
) -> wire::ResolveConflictRequest {
    let mut body = action;
    body["conflictId"] = serde_json::json!(evidence.conflict.id);
    body["expectedRevision"] = serde_json::json!(evidence.revision);
    serde_json::from_value(body).unwrap()
}

fn actions(evidence: &wire::ConflictEvidence, element: Element) -> [serde_json::Value; 4] {
    use serde_json::json;
    [
        json!({"pickClaim": evidence.claims[0].id}),
        json!({"enteredValue": {"subject": ElementMapping::subject_reference(element),
            "value": {"name": {"name": "reviewed", "role": "NAME_ROLE_PRIMARY"}}}}),
        json!({"keepAliases": {"claimIds": evidence.claims.iter().map(|claim| &claim.id).collect::<Vec<_>>()}}),
        json!({"policy": {"combiner": "POLICY_COMBINER_PRIMARY_WITH_ALIASES"}}),
    ]
}

#[tokio::test]
async fn all_choices_apply_through_the_typed_api_with_complete_history_and_undo() {
    for level in [
        TrackingLevel::Complete,
        TrackingLevel::Reduced,
        TrackingLevel::Minimal,
    ] {
        for index in 0..4 {
            let harness =
                Harness::with_config(OperationsConfig::builder().tracking_level(level).build());
            let element = names(&harness);
            let before = current(&harness).await;
            let action = resolve_request(&before, actions(&before, element)[index].clone());
            survives(&action);
            let who = human("mcp", "reviewer");
            let client = harness.annotation(&who);
            let first = client
                .resolve_conflict(action.clone())
                .await
                .unwrap()
                .into_owned();
            survives(&first);
            assert_eq!(first.receipt.claim_id, "");
            let details = client
                .list_conflicts(wire::ListConflictsRequest::default())
                .await
                .unwrap()
                .into_owned();
            survives(&details);
            let review = &details.details[0].reviews[0];
            let mut historical = before.clone();
            let mut conflict = historical.conflict.into_option().unwrap();
            conflict.status = wire::ConflictStatus::CONFLICT_STATUS_SUPERSEDED.into();
            historical.conflict = conflict.into();
            assert_eq!(review.evidence.as_option(), Some(&historical));
            assert!(review.resolution.is_set());
            assert_eq!(
                harness
                    .api
                    .operations()
                    .claims(element)
                    .unwrap()
                    .continue_value()
                    .expect("test operation completed")
                    .iter()
                    .filter(|claim| before
                        .claims
                        .iter()
                        .any(|old| old.id == claim.id().to_string()))
                    .filter(|claim| claim.status() == precision_claims::ClaimStatus::Active)
                    .count(),
                2
            );
            if index == 3 {
                assert!(details.details[0].current.is_set());
                assert_eq!(
                    client.resolve_conflict(action).await.unwrap_err().code,
                    ErrorCode::Aborted
                );
            } else {
                assert!(!details.details[0].current.is_set());
                exact_repeat(&harness, &who, action, &first).await;
            }
            client
                .undo(wire::UndoRequest {
                    sequence: Some(first.receipt.sequence),
                    ..Default::default()
                })
                .await
                .unwrap();
            assert_eq!(current(&harness).await, before);
            client
                .redo(wire::RedoRequest {
                    sequence: Some(first.receipt.sequence),
                    ..Default::default()
                })
                .await
                .unwrap();
            assert_eq!(
                client
                    .list_conflicts(wire::ListConflictsRequest::default())
                    .await
                    .unwrap()
                    .into_owned(),
                details
            );
        }
    }
}

#[tokio::test]
async fn malformed_actions_and_llm_context_never_write_even_under_minimal_tracking() {
    use serde_json::json;
    let harness = Harness::with_config(
        OperationsConfig::builder()
            .tracking_level(TrackingLevel::Minimal)
            .build(),
    );
    let element = names(&harness);
    let before = current(&harness).await;
    let header = json!({"conflictId": before.conflict.id, "expectedRevision": before.revision});
    let sequence = harness
        .api
        .operations()
        .project()
        .journal()
        .last_sequence()
        .unwrap();
    for action in [
        json!({}),
        json!({"conflictId": "", "pickClaim": before.claims[0].id}),
        json!({"expectedRevision": "AB".repeat(32), "pickClaim": before.claims[0].id}),
        json!({"pickClaim": "AB".repeat(32)}),
        json!({"keepAliases": {}}),
        json!({"keepAliases": {"claimIds": ["gg".repeat(32)]}}),
        json!({"enteredValue": {}}),
        json!({"enteredValue": {"subject": {}}}),
        json!({"enteredValue": {"subject": ElementMapping::subject_reference(element), "value": {}}}),
        json!({"policy": {}}),
        json!({"policy": {"combiner": 999}}),
        json!({"policy": {"combiner": "POLICY_COMBINER_PRIMARY_WITH_ALIASES", "ranking": [{}]}}),
    ] {
        let mut body = header.clone();
        body.as_object_mut()
            .unwrap()
            .extend(action.as_object().unwrap().clone());
        let error = RawCall::send(
            &harness.transport,
            &human("cli", "reviewer"),
            RESOLVE,
            &body.to_string(),
        )
        .await
        .unwrap_err();
        assert_eq!(error.code(), "invalid_argument", "{body}");
    }
    for action in actions(&before, element) {
        let request = resolve_request(&before, action);
        assert_eq!(
            harness
                .annotation(&llm("mcp", "reviewer", "exact-model"))
                .resolve_conflict(request)
                .await
                .unwrap_err()
                .code,
            ErrorCode::PermissionDenied
        );
    }
    assert_eq!(current(&harness).await, before);
    assert_eq!(
        harness
            .api
            .operations()
            .project()
            .journal()
            .last_sequence()
            .unwrap(),
        sequence
    );
    assert_eq!(
        harness
            .api
            .operations()
            .conflict_details()
            .unwrap()
            .continue_value()
            .expect("test operation completed")[0]
            .reviews()
            .len(),
        0
    );
}

#[tokio::test]
async fn unrelated_values_and_unknown_participants_preserve_the_original_contest() {
    use serde_json::json;
    let harness = Harness::new();
    let element = names(&harness);
    let before = current(&harness).await;
    let sequence = harness
        .api
        .operations()
        .project()
        .journal()
        .last_sequence()
        .unwrap();
    let foreign = Element::Type {
        type_id: TypeId::from_digest([22; 32]),
    };
    for action in [
        json!({"pickClaim": "ab".repeat(32)}),
        json!({"keepAliases": {"claimIds": ["ab".repeat(32)]}}),
        json!({"enteredValue": {"subject": ElementMapping::subject_reference(foreign),
            "value": {"name": {"name": "unrelated", "role": "NAME_ROLE_PRIMARY"}}}}),
        json!({"enteredValue": {"subject": ElementMapping::subject_reference(element),
            "value": {"dataType": {"size": "32"}}}}),
        json!({"policy": {"combiner": "POLICY_COMBINER_PICK_ONE"}}),
    ] {
        assert_eq!(
            harness
                .annotation(&human("cli", "reviewer"))
                .resolve_conflict(resolve_request(&before, action))
                .await
                .unwrap_err()
                .code,
            ErrorCode::InvalidArgument
        );
    }
    assert_eq!(current(&harness).await, before);
    assert_eq!(
        harness
            .api
            .operations()
            .project()
            .journal()
            .last_sequence()
            .unwrap(),
        sequence
    );
}

async fn exact_repeat(
    harness: &Harness,
    who: &precision_attribution::AttributionRecord,
    action: wire::ResolveConflictRequest,
    first: &wire::ResolveConflictResponse,
) {
    let sequence = harness
        .api
        .operations()
        .project()
        .journal()
        .last_sequence()
        .unwrap();
    assert_eq!(
        &harness
            .annotation(who)
            .resolve_conflict(action.clone())
            .await
            .unwrap()
            .into_owned(),
        first
    );
    let json_result = RawCall::send(
        &harness.transport,
        who,
        RESOLVE,
        &serde_json::to_string(&action).unwrap(),
    )
    .await
    .unwrap();
    assert_eq!(
        &serde_json::from_str::<wire::ResolveConflictResponse>(&json_result).unwrap(),
        first
    );
    assert_eq!(
        harness
            .api
            .operations()
            .project()
            .journal()
            .last_sequence()
            .unwrap(),
        sequence
    );
}

#[tokio::test]
async fn duplicate_alias_admission_refuses_the_whole_api_action_before_canonicalization() {
    const ALIAS_ENTRY_LIMIT: usize = 16;
    let harness = Harness::with_config(
        OperationsConfig::builder()
            .bounds(
                precision_resource_bounds::ResourceBounds::builder()
                    .entry_count(ALIAS_ENTRY_LIMIT as u64)
                    .build(),
            )
            .build(),
    );
    names(&harness);
    let before = current(&harness).await;
    let sequence = harness
        .api
        .operations()
        .project()
        .journal()
        .last_sequence()
        .unwrap();
    let action = resolve_request(
        &before,
        serde_json::json!({"keepAliases": {
            "claimIds": vec![before.claims[0].id.clone(); ALIAS_ENTRY_LIMIT + 1]
        }}),
    );
    assert_eq!(
        harness
            .annotation(&human("cli", "reviewer"))
            .resolve_conflict(action)
            .await
            .unwrap_err()
            .code,
        ErrorCode::ResourceExhausted
    );
    assert_eq!(
        harness
            .api
            .operations()
            .project()
            .journal()
            .last_sequence()
            .unwrap(),
        sequence
    );
    assert_eq!(current(&harness).await, before);
    assert_eq!(
        harness
            .api
            .operations()
            .conflict_details()
            .unwrap()
            .continue_value()
            .expect("test operation completed")[0]
            .reviews()
            .len(),
        0
    );
}
