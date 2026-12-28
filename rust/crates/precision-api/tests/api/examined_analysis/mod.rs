mod evidence_paging;
mod support;

use crate::support::{Harness, attested_native_parts as parts, discard_catalog, human};
use precision_api::RawCall;
use precision_claims::ConflictResolutionAction;
use precision_contract::precision::annotation::v1 as wire;
use precision_operations::OperationsConfig;
use support::{RESOLVE, check, list, seeded};

#[tokio::test]
async fn native_current_and_acknowledgement_preserve_original_evidence_through_connect() {
    let (harness, _, examined) = seeded();
    let original = list(&harness).await;
    let current = original
        .details
        .iter()
        .find_map(|details| details.current.as_option())
        .unwrap();
    check(&examined, current.analysis.as_option().unwrap());
    let who = human("native-api-review", "bob");
    let request = wire::AcknowledgeConflictRequest {
        conflict_id: current.conflict.id.clone(),
        expected_revision: current.revision.clone(),
        ..Default::default()
    };
    harness
        .annotation(&who)
        .acknowledge_conflict(request.clone())
        .await
        .unwrap();
    let sequence = harness
        .api
        .operations()
        .project()
        .journal()
        .last_sequence()
        .unwrap();
    RawCall::send(
        &harness.transport,
        &who,
        "/precision.annotation.v1.AnnotationService/AcknowledgeConflict",
        &serde_json::to_string(&request).unwrap(),
    )
    .await
    .unwrap();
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
    let acknowledged = list(&harness).await;
    let review = acknowledged
        .details
        .iter()
        .flat_map(|details| &details.reviews)
        .next()
        .unwrap();
    check(&examined, review.evidence.analysis.as_option().unwrap());
    harness.api.operations().checkpoint().unwrap();
    let reopened = harness.reopened_with_parts(OperationsConfig::builder().build(), parts());
    let restarted = list(&reopened).await;
    assert_eq!(acknowledged.conflicts.len(), 1);
    assert_eq!(restarted.conflicts, acknowledged.conflicts);
    let review = restarted
        .details
        .iter()
        .flat_map(|details| &details.reviews)
        .next()
        .unwrap();
    check(&examined, review.evidence.analysis.as_option().unwrap());
}

#[expect(
    clippy::too_many_lines,
    reason = "one scenario walked step by step, its order being what it checks"
)]
async fn pinned_proof_survives_recovery(cache_loss: bool) {
    let (harness, original_claim, examined) = seeded();
    let before = list(&harness).await;
    let current = before
        .details
        .iter()
        .find_map(|details| details.current.as_option())
        .unwrap();
    let who = human("native-api-review", "bob");
    let request: wire::ResolveConflictRequest = serde_json::from_value(serde_json::json!({
        "conflictId": current.conflict.id, "expectedRevision": current.revision, "pickClaim": original_claim.id().to_string()
    })).unwrap();
    harness
        .annotation(&who)
        .resolve_conflict(request.clone())
        .await
        .unwrap();
    let sequence = harness
        .api
        .operations()
        .project()
        .journal()
        .last_sequence()
        .unwrap();
    let history = list(&harness).await;
    let review = history
        .details
        .iter()
        .flat_map(|details| &details.reviews)
        .next()
        .unwrap();
    check(&examined, review.evidence.analysis.as_option().unwrap());
    let Some(wire::conflict_resolution_action::Action::Claims(action)) = &review.resolution.action
    else {
        panic!("native pick requires a retained human action")
    };
    assert_eq!(action.claims.len(), 1);
    for claim in &action.claims {
        check(&examined, claim.decision.analysis.as_option().unwrap());
    }
    harness.api.operations().checkpoint().unwrap();
    let directory = harness.into_directory();
    if cache_loss {
        discard_catalog(&directory);
    }
    let reopened = Harness::open_directory(directory, OperationsConfig::builder().build(), parts());
    let recovered = list(&reopened).await;
    assert_eq!(recovered.conflicts, []);
    assert_eq!(recovered.details, history.details);
    RawCall::send(
        &reopened.transport,
        &who,
        RESOLVE,
        &serde_json::to_string(&request).unwrap(),
    )
    .await
    .unwrap();
    assert_eq!(
        reopened
            .api
            .operations()
            .project()
            .journal()
            .last_sequence()
            .unwrap(),
        sequence
    );
    reopened
        .api
        .operations()
        .undo(Some(sequence), &who)
        .unwrap()
        .continue_value()
        .expect("test operation completed");
    // A restart keeps a validated namespace current; a lost catalogue waits for reconstruction.
    let expected = if cache_loss { vec![] } else { before.conflicts };
    assert_eq!(list(&reopened).await.conflicts, expected);
    reopened
        .api
        .operations()
        .redo(Some(sequence), &who)
        .unwrap()
        .continue_value()
        .expect("test operation completed");
    let redone = list(&reopened).await;
    assert_eq!(redone.details, history.details);
    let domain = reopened
        .api
        .operations()
        .conflict_details()
        .unwrap()
        .continue_value()
        .expect("test operation completed");
    let retained = domain
        .iter()
        .flat_map(precision_operations::ConflictDetails::reviews)
        .next()
        .unwrap()
        .acknowledgement();
    assert_eq!(retained.analysis(), Some(&examined));
    let Some(ConflictResolutionAction::Claims { claims }) = retained.resolution() else {
        panic!("canonical pin requires its original causal claim")
    };
    assert!(
        claims
            .iter()
            .all(|claim| claim.content().decision().unwrap().analysis() == Some(&examined))
    );
}

#[tokio::test]
async fn native_pin_exposes_both_original_proof_copies_after_restart_and_undo_redo() {
    pinned_proof_survives_recovery(false).await;
}

#[tokio::test]
async fn native_pin_exposes_original_proofs_after_actual_catalog_loss_and_undo_redo() {
    pinned_proof_survives_recovery(true).await;
}

#[tokio::test]
async fn native_evidence_fetch_serves_the_referenced_evidence_by_its_address() {
    let (harness, _, _) = seeded();
    let listed = list(&harness).await;
    let current = listed
        .details
        .iter()
        .find_map(|details| details.current.as_option())
        .unwrap();
    let address = current.analysis.as_option().unwrap().namespaces[0]
        .evidence_address
        .clone();
    let who = human("native-api-reader", "reader");
    let fetched = harness
        .annotation(&who)
        .get_examined_evidence(wire::GetExaminedEvidenceRequest {
            evidence_address: address.clone(),
            ..Default::default()
        })
        .await
        .unwrap()
        .into_owned();
    let stored = harness
        .api
        .operations()
        .project()
        .journal()
        .namespace_evidence_page(
            precision_claims::EvidenceAddress::new(
                address
                    .parse::<precision_binary_model::InputIdentity>()
                    .unwrap(),
            ),
            0,
        )
        .unwrap()
        .continue_value()
        .expect("test operation completed")
        .unwrap()
        .records()
        .to_vec();
    assert_eq!(fetched.namespaces.len(), stored.len());
    for (record, held) in fetched.namespaces.iter().zip(&stored) {
        assert_eq!(record.namespace_id, held.namespace.identity().to_string());
        assert_eq!(record.evidence_address, address);
        assert_eq!(record.reads.len(), held.reads.observations().len());
        assert_eq!(
            record.references.len(),
            held.qualification.references().len()
        );
    }
    assert_eq!(fetched.next_page_token, None);
}
