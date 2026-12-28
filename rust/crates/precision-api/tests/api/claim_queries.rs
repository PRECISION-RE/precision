//! Complete retained assertion values and provenance across every tracking level and subject.

use precision_api::{ClaimMapping, ElementMapping, RawCall};
use precision_attribution::{AttributionRecord, DecisionOrigin, LlmParticipation, TrackingLevel};
use precision_binary_model::{
    BitCount, ByteCount, FileOffset, ImageStage, InputIdentity, StageAddress, StageRange,
    VirtualAddress,
};
use precision_claims::*;
use precision_contract::precision::annotation::v1 as wire;
use precision_types::{FieldIndex, IntegerValue, TypeId};
use serde_json::{Value, json};

use crate::support::{Harness, assertions, human, llm, mapping_claim, stage_name, survives};

#[test]
fn every_assertion_family_preserves_its_typed_payload_in_both_image_stages() {
    let input = InputIdentity::of_content(b"claim values");
    for start in [
        StageAddress::FileImage(FileOffset::new(0x200)),
        StageAddress::RuntimeImage(VirtualAddress::new(0x0040_1000)),
    ] {
        for (value, expected) in assertions(start) {
            let claim = mapping_claim(
                Element::new(input, start),
                value,
                SourceClass::HumanDecision,
            );
            let record = ClaimMapping::claim(&claim);
            survives(&record);
            assert_eq!(serde_json::to_value(&*record.value).unwrap(), expected);
            assert_eq!(record.id, claim.id().to_string());
            assert_eq!(
                ElementMapping::subject(&record.fact.subject).unwrap(),
                claim.content().element()
            );
            assert_eq!(record.anchor.input, input.to_string());
            assert_eq!(
                serde_json::to_value(record.anchor.stage).unwrap(),
                stage_name(start)
            );
        }
    }
}

#[test]
fn alternative_membership_name_return_and_table_states_remain_distinct() {
    let start = StageAddress::FileImage(FileOffset::new(0));
    let subject = Element::new(InputIdentity::of_content(b"alternatives"), start);
    let cases = [
        (
            FactValue::NoReturn {
                behavior: ReturnBehavior::Returns,
            },
            json!({"noReturn":"RETURN_BEHAVIOR_RETURNS"}),
        ),
        (
            FactValue::Name {
                name: SymbolName::new("primary").unwrap(),
                role: NameRole::Primary,
            },
            json!({"name":{"name":"primary","role":"NAME_ROLE_PRIMARY"}}),
        ),
        (
            FactValue::CallTargets {
                targets: SetAssertion::builder()
                    .members(std::collections::BTreeSet::default())
                    .extent(SetExtent::Open)
                    .build(),
            },
            json!({"callTargets":{"extent":"SET_EXTENT_OPEN"}}),
        ),
        (
            FactValue::SwitchLayout {
                layout: SwitchLayout::builder()
                    .storage(StageRange::new(start, u64::MAX).unwrap())
                    .entry_size(ByteCount::new(u64::MAX))
                    .encoding(SwitchEntryEncoding::Absolute {})
                    .build()
                    .unwrap(),
            },
            json!({"switchLayout":{"storage":{"start":{"stage":"IMAGE_STAGE_FILE_IMAGE"},"length":u64::MAX.to_string()},"entrySize":u64::MAX.to_string(),"absolute":true}}),
        ),
        (
            FactValue::FunctionBoundaries {
                body: FunctionBody::new(vec![
                    StageRange::new(start, 1).unwrap(),
                    StageRange::new(StageAddress::FileImage(FileOffset::new(8)), 1).unwrap(),
                ])
                .unwrap(),
            },
            json!({"functionBoundaries":{"ranges":[{"start":{"stage":"IMAGE_STAGE_FILE_IMAGE"},"length":"1"},{"start":{"stage":"IMAGE_STAGE_FILE_IMAGE","address":"8"},"length":"1"}]}}),
        ),
    ];
    for (value, expected) in cases {
        let record =
            ClaimMapping::claim(&mapping_claim(subject, value, SourceClass::HumanDecision));
        survives(&record);
        assert_eq!(serde_json::to_value(&*record.value).unwrap(), expected);
    }
    for (kind, expected_kind) in [
        (CrossReferenceKind::Call, "CROSS_REFERENCE_KIND_CALL"),
        (CrossReferenceKind::Jump, "CROSS_REFERENCE_KIND_JUMP"),
    ] {
        let value = FactValue::CrossReferences {
            assertion: ReferenceAssertion::builder()
                .reference(CrossReference::builder().target(start).kind(kind).build())
                .membership(Membership::Included)
                .build(),
        };
        let record =
            ClaimMapping::claim(&mapping_claim(subject, value, SourceClass::HumanDecision));
        survives(&record);
        assert_eq!(
            serde_json::to_value(&*record.value).unwrap(),
            json!({"crossReference":{"kind":expected_kind,"target":{"stage":"IMAGE_STAGE_FILE_IMAGE"},"membership":"REFERENCE_MEMBERSHIP_INCLUDED"}})
        );
    }
}

#[tokio::test]
async fn address_queries_keep_every_family_and_do_not_mix_image_stages() {
    let harness = Harness::new();
    let who = human("mcp", "alice");
    let input = harness.load_small_image(&who).await.parse().unwrap();
    for start in [
        StageAddress::FileImage(FileOffset::new(0x200)),
        StageAddress::RuntimeImage(VirtualAddress::new(0x0040_1000)),
    ] {
        let subject = Element::new(input, start);
        let cases = assertions(start);
        let mut expected = std::collections::BTreeMap::new();
        for (value, payload) in cases {
            let receipt = harness
                .api
                .operations()
                .decide_fact(subject, value, &who)
                .unwrap()
                .continue_value()
                .expect("test operation completed");
            expected.insert(receipt.claim().unwrap().to_string(), payload);
        }
        let response = harness
            .annotation(&who)
            .get_claims(wire::GetClaimsRequest {
                subject: ElementMapping::subject_reference(subject).into(),
                ..wire::GetClaimsRequest::default()
            })
            .await
            .unwrap()
            .into_owned();
        survives(&response);
        assert_eq!(response.claims.len(), expected.len());
        assert!(
            response
                .claims
                .windows(2)
                .all(|pair| pair[0].id < pair[1].id)
        );
        for record in response.claims {
            assert_eq!(
                ElementMapping::subject(&record.fact.subject).unwrap(),
                subject
            );
            assert_eq!(
                serde_json::to_value(&*record.value).unwrap(),
                expected[&record.id]
            );
            assert_eq!(record.status, wire::ClaimStatus::CLAIM_STATUS_ACTIVE);
        }
    }
}

fn participation_without_model() -> AttributionRecord {
    AttributionRecord::builder()
        .client(precision_attribution::ClientName::new("mcp").unwrap())
        .author(precision_attribution::AuthorName::new("alice").unwrap())
        .llm(LlmParticipation::new(None, DecisionOrigin::Human))
        .build()
}

fn provenance_claim(
    subject: Element,
    dependency: FactKey,
    who: &AttributionRecord,
    level: TrackingLevel,
) -> Claim {
    Claim::new(
        ClaimContent::builder()
            .bounds(&precision_resource_bounds::ResourceBounds::default())
            .element(subject)
            .value(FactValue::DataType {
                assertion: DataTypeAssertion::FieldObservedInteger {
                    index: FieldIndex::new(u32::MAX),
                    value: IntegerValue::from_signed_bytes_be(&[0x01, 0x00]),
                },
            })
            .source(SourceClass::DebugInformation)
            .producer(
                Producer::builder()
                    .name(ProducerName::new("importer").unwrap())
                    .version(ProducerVersion::new("1.2.3+exact").unwrap())
                    .build(),
            )
            .attribution(level.project(who))
            .evidence(EvidenceClass::Reanchored)
            .anchor(
                ImageAnchor::builder()
                    .input(InputIdentity::of_content(b"other build"))
                    .stage(ImageStage::RuntimeImage)
                    .build(),
            )
            .detail(EvidenceDetail::new("exact reason\nsecond line").unwrap())
            .dependencies(vec![dependency])
            .build()
            .unwrap(),
    )
    .retracted()
}

fn check_identity(record: &wire::ClaimRecord, who: &AttributionRecord, level: TrackingLevel) {
    let identity = serde_json::to_value(&*record.attribution).unwrap();
    match level {
        TrackingLevel::Complete => {
            assert_eq!(identity["complete"]["client"], "mcp");
            assert_eq!(identity["complete"]["author"], "alice");
            assert_eq!(
                identity["complete"].get("llm").is_some(),
                who.llm().is_some()
            );
            if who.llm().is_some() {
                assert_eq!(
                    identity["complete"]["llm"]
                        .get("model")
                        .and_then(Value::as_str),
                    who.model().map(precision_attribution::ModelName::as_str)
                );
                assert_eq!(
                    identity["complete"]["llm"]["decisionOrigin"],
                    if who.decision_origin() == DecisionOrigin::Human {
                        "DECISION_ORIGIN_HUMAN"
                    } else {
                        "DECISION_ORIGIN_LLM"
                    }
                );
            }
        }
        TrackingLevel::Reduced => assert_eq!(
            identity,
            json!({"reduced":{"client":"mcp","decisionOrigin":if who.decision_origin() == DecisionOrigin::Human { "DECISION_ORIGIN_HUMAN" } else { "DECISION_ORIGIN_LLM" }}})
        ),
        TrackingLevel::Minimal => assert_eq!(identity, json!({"minimal":{"client":"mcp"}})),
    }
}

#[test]
fn retained_provenance_preserves_tracking_presence_anchors_dependencies_and_retirement() {
    let subject = Element::Type {
        type_id: TypeId::from_digest([9; 32]),
    };
    let dependency = FactKey::builder()
        .element(subject)
        .kind(FactKind::Prototype)
        .build()
        .with_component(FactComponent::Parameter {
            index: precision_abi::ParameterIndex::new(u32::MAX),
        });
    for who in [
        human("mcp", "alice"),
        llm("mcp", "alice", "exact-model"),
        participation_without_model(),
    ] {
        for level in [
            TrackingLevel::Complete,
            TrackingLevel::Reduced,
            TrackingLevel::Minimal,
        ] {
            let claim = provenance_claim(subject, dependency, &who, level);
            let record = ClaimMapping::claim(&claim);
            survives(&record);
            assert_eq!(record.id, claim.id().to_string());
            assert_eq!(record.status, wire::ClaimStatus::CLAIM_STATUS_RETRACTED);
            assert_eq!(
                record.source,
                wire::SourceClass::SOURCE_CLASS_DEBUG_INFORMATION
            );
            assert_eq!(record.producer, "importer");
            assert_eq!(record.producer_version, "1.2.3+exact");
            assert_eq!(
                record.evidence,
                wire::EvidenceClass::EVIDENCE_CLASS_REANCHORED
            );
            assert_eq!(
                record.anchor.input,
                InputIdentity::of_content(b"other build").to_string()
            );
            assert_eq!(
                record.anchor.stage,
                precision_contract::precision::location::v1::ImageStage::IMAGE_STAGE_RUNTIME_IMAGE
            );
            assert_eq!(record.detail.as_deref(), Some("exact reason\nsecond line"));
            assert_eq!(record.dependencies.len(), 1);
            assert_eq!(
                ElementMapping::subject(&record.dependencies[0].subject).unwrap(),
                subject
            );
            assert_eq!(
                serde_json::to_value(&record.dependencies[0].component).unwrap(),
                json!({"parameter":u32::MAX})
            );
            check_identity(&record, &who, level);
            assert_eq!(
                serde_json::to_value(&*record.value).unwrap(),
                json!({"dataType":{"fieldObservedInteger":{"index":u32::MAX,"value":{"signedBytesBe":"AQA="}}}})
            );
        }
    }
}

#[tokio::test]
async fn retained_claim_queries_are_read_only_and_keep_owned_retired_records_through_connect_json()
{
    let harness = Harness::new();
    let who = human("cli", "alice");
    let subject = Element::Type {
        type_id: TypeId::from_digest([8; 32]),
    };
    let value = |bits| FactValue::DataType {
        assertion: DataTypeAssertion::Size {
            bits: BitCount::new(bits),
        },
    };
    let first = harness
        .api
        .operations()
        .decide_fact(subject, value(8), &who)
        .unwrap()
        .continue_value()
        .expect("test operation completed");
    let second = harness
        .api
        .operations()
        .decide_fact(subject, value(16), &who)
        .unwrap()
        .continue_value()
        .expect("test operation completed");
    let request = wire::GetClaimsRequest {
        subject: ElementMapping::subject_reference(subject).into(),
        ..wire::GetClaimsRequest::default()
    };
    let response = harness
        .annotation(&who)
        .get_claims(request.clone())
        .await
        .unwrap()
        .into_owned();
    survives(&response);
    assert_eq!(response.claims.len(), 2);
    assert_eq!(
        response
            .claims
            .iter()
            .filter(|record| record.status == wire::ClaimStatus::CLAIM_STATUS_RETRACTED)
            .map(|record| record.id.as_str())
            .collect::<Vec<_>>(),
        [first.claim().unwrap().to_string()]
    );
    assert_eq!(
        response
            .claims
            .iter()
            .filter(|record| record.status == wire::ClaimStatus::CLAIM_STATUS_ACTIVE)
            .map(|record| record.id.as_str())
            .collect::<Vec<_>>(),
        [second.claim().unwrap().to_string()]
    );
    assert!(response.claims.iter().all(|record| !record.anchor.is_set()));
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
    assert_eq!(
        harness
            .api
            .operations()
            .project()
            .journal()
            .last_sequence()
            .unwrap(),
        second.sequence()
    );
    assert_eq!(
        harness
            .annotation(&who)
            .get_claims(wire::GetClaimsRequest::default())
            .await
            .unwrap_err()
            .code,
        connectrpc::ErrorCode::InvalidArgument
    );
}
