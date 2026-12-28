//! Complete effective slots preserve scalar ties, membership evidence and every retained standing.

use precision_api::{ElementMapping, RawCall, ResolvedFactMapping};
use precision_binary_model::{BitCount, FileOffset, InputIdentity, StageAddress, VirtualAddress};
use precision_claims::*;
use precision_contract::precision::annotation::v1 as wire;
use precision_types::TypeId;
use serde_json::{Value, json};

use crate::support::{Harness, assertions, human, llm, mapping_claim, survives};

fn split_storage(second: precision_binary_model::X86Register32) -> precision_abi::ValueStorage {
    use precision_abi::{RegisterSlice, StorageLocation, StoragePiece, ValueStorage};
    use precision_binary_model::{X86Register, X86Register32};

    ValueStorage::builder()
        .size(BitCount::new(64))
        .pieces(
            [(0, X86Register32::Eax), (32, second)]
                .into_iter()
                .map(|(offset, register)| {
                    StoragePiece::builder()
                        .value_offset(BitCount::new(offset))
                        .location(StorageLocation::Register {
                            slice: RegisterSlice::builder()
                                .register(X86Register::General { register })
                                .offset(BitCount::new(0))
                                .size(BitCount::new(32))
                                .build()
                                .unwrap(),
                        })
                        .build()
                })
                .collect(),
        )
        .build()
        .unwrap()
}

#[test]
fn mismatched_source_images_remain_inapplicable_without_a_fabricated_primary_name() {
    let input = InputIdentity::of_content(b"target image");
    let subject = Element::new(input, StageAddress::FileImage(FileOffset::new(1)));
    let claim = Claim::new(
        ClaimContent::builder()
            .bounds(&precision_resource_bounds::ResourceBounds::default())
            .element(subject)
            .value(FactValue::Name {
                name: SymbolName::new("foreign").unwrap(),
                role: NameRole::Primary,
            })
            .source(SourceClass::HumanDecision)
            .producer(
                Producer::builder()
                    .name(ProducerName::new("source").unwrap())
                    .version(ProducerVersion::new("1").unwrap())
                    .build(),
            )
            .attribution(
                precision_attribution::TrackingLevel::Complete.project(&human("cli", "alice")),
            )
            .evidence(EvidenceClass::Exact)
            .anchor(
                ImageAnchor::builder()
                    .input(InputIdentity::of_content(b"different source image"))
                    .stage(precision_binary_model::ImageStage::FileImage)
                    .build(),
            )
            .build()
            .unwrap(),
    );
    let resolution = resolve(std::slice::from_ref(&claim), &Policy::default(), &[input]);
    let projected = ResolvedFactMapping::fact(resolution.fact(&claim.content().fact()).unwrap());
    survives(&projected);
    assert_eq!(
        serde_json::to_value(&projected).unwrap()["names"],
        json!({"state":"PRIMARY_NAME_STATE_ABSENT"})
    );
    assert_eq!(projected.standings.len(), 1);
    assert_eq!(projected.standings[0].claim_id, claim.id().to_string());
    assert_eq!(
        projected.standings[0].standing,
        wire::ClaimStanding::CLAIM_STANDING_INAPPLICABLE
    );
}

#[test]
fn tied_abi_locations_keep_common_bits_without_selecting_either_assertion() {
    let input = InputIdentity::of_content(b"abi ties");
    let subject = Element::new(input, StageAddress::FileImage(FileOffset::new(1)));
    let claims = [
        precision_binary_model::X86Register32::Ecx,
        precision_binary_model::X86Register32::Edx,
    ]
    .map(|second| {
        mapping_claim(
            subject,
            FactValue::CallingConvention {
                assertion: ConventionAssertion::ParameterLocation {
                    index: precision_abi::ParameterIndex::new(u32::MAX),
                    storage: split_storage(second),
                },
            },
            SourceClass::HumanDecision,
        )
    });
    let resolution = resolve(&claims, &Policy::default(), &[input]);
    let projected =
        ResolvedFactMapping::fact(resolution.fact(&claims[0].content().fact()).unwrap());
    survives(&projected);
    let json = serde_json::to_value(&projected).unwrap();
    assert_eq!(
        json["convention"]["assertion"]["unresolved"]["candidates"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    let common = &json["convention"]["commonStorage"];
    assert_eq!(common["storage"]["size"], "64");
    assert_eq!(
        common["storage"]["pieces"],
        json!([{"register":{"register":{"general":"X86_GENERAL_REGISTER32_EAX"},"size":"32"}}])
    );
    let ids: std::collections::BTreeSet<_> =
        claims.iter().map(|claim| claim.id().to_string()).collect();
    assert_eq!(
        common["claims"]
            .as_array()
            .unwrap()
            .iter()
            .map(|id| id.as_str().unwrap().to_owned())
            .collect::<std::collections::BTreeSet<_>>(),
        ids
    );
    assert_eq!(json["fact"]["component"], json!({"parameter":u32::MAX}));
}

#[test]
fn every_effective_family_retains_exact_values_and_support_in_both_stages() {
    let input = InputIdentity::of_content(b"effective facts");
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
            let resolution = resolve(std::slice::from_ref(&claim), &Policy::default(), &[input]);
            let fact = resolution.fact(&claim.content().fact()).unwrap();
            let projected = ResolvedFactMapping::fact(fact);
            survives(&projected);
            assert_eq!(
                ElementMapping::subject(&projected.fact.subject).unwrap(),
                claim.content().element()
            );
            assert_eq!(projected.standings.len(), 1);
            assert_eq!(projected.standings[0].claim_id, claim.id().to_string());
            assert_eq!(
                projected.standings[0].standing,
                wire::ClaimStanding::CLAIM_STANDING_EFFECTIVE
            );
            check_effective_value(
                &serde_json::to_value(&projected).unwrap(),
                claim.content().value().kind(),
                &expected,
                &claim.id().to_string(),
            );
        }
    }
}

fn check_effective_value(projected: &Value, kind: FactKind, expected: &Value, claim: &str) {
    let support = match kind {
        FactKind::DataType
        | FactKind::Prototype
        | FactKind::SwitchLayout
        | FactKind::FunctionBoundaries
        | FactKind::NoReturn => Some(&projected["scalar"]["resolved"]),
        FactKind::CallingConvention => Some(&projected["convention"]["assertion"]["resolved"]),
        FactKind::CallTargets | FactKind::SwitchTargets => {
            assert_eq!(projected["targets"]["closedBy"], json!([claim]));
            assert_eq!(
                projected["targets"]["entries"][0]["membership"]["resolved"],
                json!({"membership":"REFERENCE_MEMBERSHIP_INCLUDED","claims":[claim]})
            );
            let key = if kind == FactKind::CallTargets {
                "callTargets"
            } else {
                "switchTargets"
            };
            assert_eq!(
                projected["targets"]["entries"][0]["target"],
                expected[key]["members"][0]
            );
            None
        }
        FactKind::CrossReferences => {
            assert_eq!(
                projected["references"]["entries"][0]["kind"],
                expected["crossReference"]["kind"]
            );
            assert_eq!(
                projected["references"]["entries"][0]["target"],
                expected["crossReference"]["target"]
            );
            assert_eq!(
                projected["references"]["entries"][0]["membership"]["resolved"],
                json!({"membership":"REFERENCE_MEMBERSHIP_EXCLUDED","claims":[claim]})
            );
            None
        }
        FactKind::Name => {
            assert_eq!(projected["names"]["state"], "PRIMARY_NAME_STATE_ABSENT");
            assert_eq!(
                projected["names"]["aliases"],
                json!([{"name":expected["name"]["name"],"claims":[claim]}])
            );
            None
        }
        FactKind::Comment => {
            assert_eq!(
                projected["comments"]["groups"][0]["sourceClass"],
                "SOURCE_CLASS_HUMAN_DECISION"
            );
            assert_eq!(
                projected["comments"]["groups"][0]["entries"][0]["text"],
                expected["comment"]
            );
            assert_eq!(
                projected["comments"]["groups"][0]["entries"][0]["claimId"],
                claim
            );
            None
        }
    };
    if let Some(support) = support {
        assert_eq!(support["value"], *expected);
        assert_eq!(support["claims"], json!([claim]));
    }
}

#[test]
fn absent_slots_preserve_every_computed_claim_disposition_without_an_invented_value() {
    let standings = [
        (
            ClaimStanding::Effective,
            wire::ClaimStanding::CLAIM_STANDING_EFFECTIVE,
        ),
        (
            ClaimStanding::PartiallyEffective,
            wire::ClaimStanding::CLAIM_STANDING_PARTIALLY_EFFECTIVE,
        ),
        (
            ClaimStanding::Overruled,
            wire::ClaimStanding::CLAIM_STANDING_OVERRULED,
        ),
        (
            ClaimStanding::Tied,
            wire::ClaimStanding::CLAIM_STANDING_TIED,
        ),
        (
            ClaimStanding::Inapplicable,
            wire::ClaimStanding::CLAIM_STANDING_INAPPLICABLE,
        ),
        (
            ClaimStanding::Unranked,
            wire::ClaimStanding::CLAIM_STANDING_UNRANKED,
        ),
        (
            ClaimStanding::Retracted,
            wire::ClaimStanding::CLAIM_STANDING_RETRACTED,
        ),
    ];
    let expected: Vec<_> = standings
        .iter()
        .enumerate()
        .map(|(index, (_, wire))| {
            (
                ClaimId::from_digest([u8::try_from(index).unwrap(); 32]),
                *wire,
            )
        })
        .collect();
    let fact = ResolvedFact::builder()
        .fact(
            FactKey::builder()
                .element(Element::Type {
                    type_id: TypeId::from_digest([7; 32]),
                })
                .kind(FactKind::DataType)
                .build(),
        )
        .value(EffectiveValue::DataType {
            assertion: ScalarValue::Absent,
        })
        .standings(
            standings
                .iter()
                .zip(&expected)
                .map(|((domain, _), (id, _))| (*id, *domain))
                .collect(),
        )
        .build();
    let projected = ResolvedFactMapping::fact(&fact);
    survives(&projected);
    assert_eq!(
        serde_json::to_value(&projected).unwrap()["scalar"],
        json!({"absent":true})
    );
    assert_eq!(projected.standings.len(), expected.len());
    for (actual, (id, standing)) in projected.standings.iter().zip(expected) {
        assert_eq!(actual.claim_id, id.to_string());
        assert_eq!(actual.standing, standing);
    }
}

#[test]
fn conflicting_closed_sets_preserve_common_members_ties_and_complete_support() {
    let input = InputIdentity::of_content(b"set facts");
    let address = |value| StageAddress::FileImage(FileOffset::new(value));
    let subject = Element::new(input, address(1));
    let claim = |members: &[u64]| {
        mapping_claim(
            subject,
            FactValue::CallTargets {
                targets: SetAssertion::builder()
                    .members(members.iter().copied().map(address).collect())
                    .extent(SetExtent::Closed)
                    .build(),
            },
            SourceClass::HumanDecision,
        )
    };
    let claims = [claim(&[1, 2]), claim(&[1, 3])];
    let resolution = resolve(&claims, &Policy::default(), &[input]);
    let projected =
        ResolvedFactMapping::fact(resolution.fact(&claims[0].content().fact()).unwrap());
    survives(&projected);
    let json = serde_json::to_value(&projected).unwrap();
    let entries = json["targets"]["entries"].as_array().unwrap();
    assert_eq!(entries.len(), 3);
    assert!(json["targets"].get("closedBy").is_none());
    let support: std::collections::BTreeSet<_> =
        claims.iter().map(|claim| claim.id().to_string()).collect();
    let included = &entries[0]["membership"]["resolved"];
    assert_eq!(included["membership"], "REFERENCE_MEMBERSHIP_INCLUDED");
    assert_eq!(
        included["claims"]
            .as_array()
            .unwrap()
            .iter()
            .map(|id| id.as_str().unwrap().to_owned())
            .collect::<std::collections::BTreeSet<_>>(),
        support
    );
    for entry in &entries[1..] {
        let contenders = entry["membership"]["unresolved"]["candidates"]
            .as_array()
            .unwrap();
        assert_eq!(contenders.len(), 2);
        assert_eq!(
            contenders
                .iter()
                .flat_map(|candidate| candidate["claims"].as_array().unwrap())
                .map(|id| id.as_str().unwrap().to_owned())
                .collect::<std::collections::BTreeSet<_>>(),
            support
        );
    }
    assert!(
        projected
            .standings
            .iter()
            .all(|claim| claim.standing == wire::ClaimStanding::CLAIM_STANDING_PARTIALLY_EFFECTIVE)
    );
}

#[tokio::test]
#[expect(
    clippy::too_many_lines,
    reason = "one scenario walked step by step, its order being what it checks"
)]
async fn effective_queries_preserve_human_ties_retraction_and_pins_without_mutating_the_journal() {
    let harness = Harness::new();
    let alice = human("cli", "alice");
    let bob = human("cli", "bob");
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
        .decide_fact(subject, value(8), &alice)
        .unwrap()
        .continue_value()
        .expect("test operation completed");
    let second = harness
        .api
        .operations()
        .decide_fact(subject, value(16), &bob)
        .unwrap()
        .continue_value()
        .expect("test operation completed");
    let model = harness
        .api
        .operations()
        .decide_fact(subject, value(32), &llm("mcp", "model", "exact-model"))
        .unwrap()
        .continue_value()
        .expect("test operation completed");
    let request = wire::GetFactsRequest {
        subject: ElementMapping::subject_reference(subject).into(),
        ..wire::GetFactsRequest::default()
    };
    let response = harness
        .annotation(&alice)
        .get_facts(request.clone())
        .await
        .unwrap()
        .into_owned();
    survives(&response);
    assert_eq!(response.facts.len(), 1);
    let json = serde_json::to_value(&response.facts[0]).unwrap();
    assert_eq!(
        json["scalar"]["unresolved"]["candidates"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    assert_standing(
        &response,
        model.claim().unwrap(),
        wire::ClaimStanding::CLAIM_STANDING_OVERRULED,
    );
    let raw = RawCall::send(
        &harness.transport,
        &alice,
        "/precision.annotation.v1.AnnotationService/GetFacts",
        &serde_json::to_string(&request).unwrap(),
    )
    .await
    .unwrap();
    assert_eq!(
        serde_json::from_str::<wire::GetFactsResponse>(&raw).unwrap(),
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
        model.sequence()
    );
    harness
        .api
        .operations()
        .retract_claim(subject, first.claim().unwrap(), &alice)
        .unwrap()
        .continue_value()
        .expect("test operation completed");
    let after = harness
        .annotation(&alice)
        .get_facts(request)
        .await
        .unwrap()
        .into_owned();
    survives(&after);
    assert_eq!(
        serde_json::to_value(&after.facts[0]).unwrap()["scalar"]["resolved"],
        json!({"value":{"dataType":{"size":"16"}},"claims":[second.claim().unwrap().to_string()]})
    );
    assert_standing(
        &after,
        first.claim().unwrap(),
        wire::ClaimStanding::CLAIM_STANDING_RETRACTED,
    );
}

fn assert_standing(response: &wire::GetFactsResponse, id: ClaimId, standing: wire::ClaimStanding) {
    assert_eq!(
        response.facts[0]
            .standings
            .iter()
            .find(|claim| claim.claim_id == id.to_string())
            .unwrap()
            .standing,
        standing
    );
}

#[tokio::test]
async fn malformed_fact_subjects_are_rejected_without_creating_a_journal_entry() {
    let harness = Harness::new();
    let who = human("cli", "alice");
    let before = harness
        .api
        .operations()
        .project()
        .journal()
        .last_sequence()
        .unwrap();
    let malformed = wire::GetFactsRequest {
        subject: wire::SubjectRef {
            subject: Some(wire::subject_ref::Subject::from(
                precision_contract::precision::types::v1::TypeRef {
                    type_id: "A".repeat(64),
                    ..Default::default()
                },
            )),
            ..wire::SubjectRef::default()
        }
        .into(),
        ..wire::GetFactsRequest::default()
    };
    for request in [wire::GetFactsRequest::default(), malformed] {
        assert_eq!(
            harness
                .annotation(&who)
                .get_facts(request)
                .await
                .unwrap_err()
                .code,
            connectrpc::ErrorCode::InvalidArgument
        );
    }
    assert_eq!(
        harness
            .api
            .operations()
            .project()
            .journal()
            .last_sequence()
            .unwrap(),
        before
    );
}
