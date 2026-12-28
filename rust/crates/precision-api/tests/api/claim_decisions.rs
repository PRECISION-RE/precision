use crate::support::{Harness, human, mapping_claim, stage_name, survives};
use precision_api::{ClaimMapping, ElementMapping, RawCall};
use precision_attribution::TrackingLevel;
use precision_binary_model::{BitCount, FileOffset, InputIdentity, StageAddress, VirtualAddress};
use precision_claims::*;
use precision_contract::precision::annotation::v1 as wire;
use precision_journal::{ClaimEdit, EntityEdit};
use precision_types::TypeId;
use serde_json::{Value, json};

fn decision_claim(claims: &[Claim], member: Option<ConflictMember>, value: FactValue) -> Claim {
    let input = claims[0].content().element().input();
    let resolution = resolve(
        claims,
        &Policy::default(),
        &input.into_iter().collect::<Vec<_>>(),
    );
    let conflict = resolution
        .conflicts()
        .iter()
        .find(|item| item.member() == member)
        .unwrap();
    let original = claims[0].content();
    Claim::new(
        ClaimContent::builder()
            .bounds(&precision_resource_bounds::ResourceBounds::default())
            .element(original.element())
            .value(value)
            .source(SourceClass::HumanDecision)
            .producer(original.producer().clone())
            .attribution(original.attribution().clone())
            .evidence(original.evidence())
            .decision(
                ClaimDecision::builder()
                    .conflict(conflict.id())
                    .maybe_member(member)
                    .predecessors(conflict.claims().to_vec())
                    .build()
                    .unwrap(),
            )
            .build()
            .unwrap(),
    )
}

fn check_decision(claim: &Claim, expected_member: Option<&Value>) {
    let record = ClaimMapping::claim(claim);
    survives(&record);
    let projected = serde_json::to_value(&record).unwrap();
    let decision = claim.content().decision().unwrap();
    assert!(decision.analysis().is_none());
    assert!(!record.decision.analysis.is_set());
    assert!(projected["decision"].get("analysis").is_none());
    assert_eq!(
        projected["decision"]["conflict"],
        decision.conflict().to_string()
    );
    assert_eq!(
        projected["decision"]["predecessors"],
        json!(
            decision
                .predecessors()
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
        )
    );
    assert_eq!(projected["decision"].get("member"), expected_member);
    assert_eq!(record.id, claim.id().to_string());
    assert_eq!(
        ElementMapping::subject(&record.fact.subject).unwrap(),
        claim.content().element()
    );
}

#[test]
fn causal_member_identity_preserves_each_family_relation_and_image_stage() {
    let input = InputIdentity::of_content(b"causal member projection");
    for start in [
        StageAddress::FileImage(FileOffset::new(0x200)),
        StageAddress::RuntimeImage(VirtualAddress::new(0x0040_1000)),
    ] {
        let subject = Element::new(input, start);
        let included = SetAssertion::builder()
            .members([start].into())
            .extent(SetExtent::Closed)
            .build();
        let excluded = SetAssertion::builder()
            .members(std::collections::BTreeSet::default())
            .extent(SetExtent::Closed)
            .build();
        let address = json!({"stage":stage_name(start),"address":start.get().to_string()});
        for (member, values, expected) in [
            (
                ConflictMember::CallTarget { target: start },
                [
                    FactValue::CallTargets {
                        targets: included.clone(),
                    },
                    FactValue::CallTargets {
                        targets: excluded.clone(),
                    },
                ],
                json!({"callTarget":address}),
            ),
            (
                ConflictMember::SwitchTarget { target: start },
                [
                    FactValue::SwitchTargets {
                        targets: included.clone(),
                    },
                    FactValue::SwitchTargets {
                        targets: excluded.clone(),
                    },
                ],
                json!({"switchTarget":address}),
            ),
        ] {
            let claims =
                values.map(|value| mapping_claim(subject, value, SourceClass::HumanDecision));
            let chosen = decision_claim(&claims, Some(member), claims[1].content().value().clone());
            check_decision(&chosen, Some(&expected));
            assert!(!ClaimMapping::claim(&claims[0]).decision.is_set());
        }
        for kind in CrossReferenceKind::ALL {
            let reference = CrossReference::builder().target(start).kind(kind).build();
            let claims = [Membership::Included, Membership::Excluded].map(|membership| {
                mapping_claim(
                    subject,
                    FactValue::CrossReferences {
                        assertion: ReferenceAssertion::builder()
                            .reference(reference)
                            .membership(membership)
                            .build(),
                    },
                    SourceClass::HumanDecision,
                )
            });
            let chosen = decision_claim(
                &claims,
                Some(ConflictMember::CrossReference { reference }),
                claims[1].content().value().clone(),
            );
            let relation = match kind {
                CrossReferenceKind::Call => "CROSS_REFERENCE_KIND_CALL",
                CrossReferenceKind::Jump => "CROSS_REFERENCE_KIND_JUMP",
                CrossReferenceKind::Data => "CROSS_REFERENCE_KIND_DATA",
            };
            check_decision(
                &chosen,
                Some(&json!({"crossReference":{"kind":relation,"target":address}})),
            );
        }
    }
}

fn type_claims() -> [Claim; 2] {
    let subject = Element::Type {
        type_id: TypeId::from_digest([9; 32]),
    };
    [8, 16].map(|bits| {
        mapping_claim(
            subject,
            FactValue::DataType {
                assertion: DataTypeAssertion::Size {
                    bits: BitCount::new(bits),
                },
            },
            SourceClass::HumanDecision,
        )
    })
}

#[test]
fn whole_fact_and_retracted_causal_records_keep_independent_type_identity() {
    let originals = type_claims();
    for original in &originals {
        let projected = serde_json::to_value(ClaimMapping::claim(original)).unwrap();
        assert!(projected.get("decision").is_none());
    }
    let decision = decision_claim(&originals, None, originals[0].content().value().clone());
    check_decision(&decision, None);
    let retracted = decision.retracted();
    check_decision(&retracted, None);
    assert_eq!(
        ClaimMapping::claim(&retracted).status,
        wire::ClaimStatus::CLAIM_STATUS_RETRACTED
    );
    assert!(!ClaimMapping::claim(&retracted).anchor.is_set());
}

#[tokio::test]
async fn retained_queries_and_review_history_keep_complete_causal_records() {
    let harness = Harness::new();
    let who = human("cli", "reviewer");
    let originals = type_claims();
    let mut chosen = originals
        .iter()
        .map(|original| decision_claim(&originals, None, original.content().value().clone()))
        .collect::<Vec<_>>();
    chosen.sort_by_key(Claim::id);
    let subject = originals[0].content().element();
    harness
        .api
        .operations()
        .project()
        .append(
            TrackingLevel::Complete.project(&who),
            vec![EntityEdit::new(
                subject,
                originals
                    .into_iter()
                    .chain(chosen.clone())
                    .map(ClaimEdit::assert)
                    .collect(),
            )],
        )
        .unwrap()
        .continue_value()
        .expect("test operation completed");
    let client = harness.annotation(&who);
    let request = wire::GetClaimsRequest {
        subject: ElementMapping::subject_reference(subject).into(),
        ..Default::default()
    };
    let response = client
        .get_claims(request.clone())
        .await
        .unwrap()
        .into_owned();
    survives(&response);
    assert_eq!(
        response
            .claims
            .iter()
            .filter(|record| record.decision.is_set())
            .count(),
        2
    );
    let raw = RawCall::send(
        &harness.transport,
        &who,
        "/precision.annotation.v1.AnnotationService/GetClaims",
        &serde_json::to_string(&request).unwrap(),
    )
    .await
    .unwrap();
    assert_eq!(
        serde_json::from_str::<wire::GetClaimsResponse>(&raw).unwrap(),
        response
    );
    let before = client
        .list_conflicts(wire::ListConflictsRequest::default())
        .await
        .unwrap()
        .into_owned();
    assert_eq!(before.details.len(), 1);
    let evidence = &before.details[0].current;
    assert_eq!(
        evidence.claims,
        chosen.iter().map(ClaimMapping::claim).collect::<Vec<_>>()
    );
    client
        .acknowledge_conflict(wire::AcknowledgeConflictRequest {
            conflict_id: evidence.conflict.id.clone(),
            expected_revision: evidence.revision.clone(),
            ..Default::default()
        })
        .await
        .unwrap();
    let after = client
        .list_conflicts(wire::ListConflictsRequest::default())
        .await
        .unwrap()
        .into_owned();
    survives(&after);
    assert_eq!(after.details[0].reviews.len(), 1);
    let mut reviewed = (**evidence).clone();
    reviewed.conflict = wire::Conflict {
        status: wire::ConflictStatus::CONFLICT_STATUS_ACKNOWLEDGED.into(),
        ..(*reviewed.conflict).clone()
    }
    .into();
    assert_eq!(*after.details[0].reviews[0].evidence, reviewed);
}
