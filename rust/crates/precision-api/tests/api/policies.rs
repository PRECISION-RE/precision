//! Typed policy queries and atomic attributed overrides through the shared Connect boundary.

use crate::support::{Harness, human, llm, survives};
use connectrpc::ErrorCode;
use precision_api::{PolicyInputMapping, PolicyMapping, RawCall};
use precision_binary_model::{FileOffset, StageAddress, VirtualAddress};
use precision_claims::{
    Combiner, Element, EvidenceClass, FactComponent, FactKey, FactKind, KindPolicy, OverrideTarget,
    Policy, PolicyOverride, RankEntry, SourceClass,
};
use precision_contract::precision::annotation::v1 as wire;
use precision_operations::OperationsConfig;
use precision_resource_bounds::ResourceBounds;
use precision_types::{FieldIndex, FieldProperty, TypeId};
use serde_json::json;

fn subject() -> Element {
    Element::Type {
        type_id: TypeId::from_digest([9; 32]),
    }
}
fn decision(target: OverrideTarget, policy: &KindPolicy) -> wire::OverrideArbitrationPolicyRequest {
    wire::OverrideArbitrationPolicyRequest {
        target: PolicyMapping::target(target).into(),
        policy: PolicyMapping::kind_policy(policy).into(),
        ..Default::default()
    }
}
fn priorities(combiner: Combiner) -> KindPolicy {
    KindPolicy::builder()
        .combiner(combiner)
        .ranking(
            SourceClass::ALL
                .into_iter()
                .flat_map(|source| {
                    [
                        RankEntry::any(source),
                        RankEntry::only()
                            .source(source)
                            .evidence(EvidenceClass::Exact)
                            .build(),
                        RankEntry::only()
                            .source(source)
                            .evidence(EvidenceClass::Reanchored)
                            .build(),
                        RankEntry::only()
                            .source(source)
                            .evidence(EvidenceClass::Unanchored)
                            .build(),
                    ]
                })
                .collect(),
        )
        .build()
}

#[tokio::test]
async fn complete_base_rows_and_optional_evidence_preserve_order_through_both_codecs() {
    let harness = Harness::new();
    let who = human("cli", "alice");
    let client = harness.annotation(&who);
    let before = harness
        .api
        .operations()
        .project()
        .journal()
        .last_sequence()
        .unwrap();
    let response = client
        .get_arbitration_policy(wire::GetArbitrationPolicyRequest::default())
        .await
        .unwrap()
        .into_owned();
    survives(&response);
    assert_eq!(
        response.policy,
        PolicyMapping::policy(&Policy::default()).into()
    );
    assert_eq!(response.policy.base_rows.len(), FactKind::ALL.len());
    for (kind, row) in FactKind::ALL.into_iter().zip(&response.policy.base_rows) {
        let policy = priorities(Policy::default().base(kind).combiner());
        let encoded = PolicyMapping::kind_policy(&policy);
        survives(&encoded);
        assert_eq!(
            PolicyInputMapping::policy(&encoded, &ResourceBounds::default()).unwrap(),
            policy
        );
        let json = serde_json::to_value(&encoded).unwrap();
        assert!(json["ranking"][0].get("evidence").is_none());
        assert_eq!(json["ranking"][1]["evidence"], "EVIDENCE_CLASS_EXACT");
        assert_eq!(
            PolicyInputMapping::policy(&row.policy, &ResourceBounds::default()).unwrap(),
            *Policy::default().base(kind)
        );
    }
    let json = RawCall::send(
        &harness.transport,
        &who,
        "/precision.annotation.v1.AnnotationService/GetArbitrationPolicy",
        "{}",
    )
    .await
    .unwrap();
    assert_eq!(
        serde_json::from_str::<wire::GetArbitrationPolicyResponse>(&json).unwrap(),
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
        before
    );
}

#[tokio::test]
async fn every_kind_override_preserves_context_and_exact_repeat_receipts() {
    let harness = Harness::new();
    let who = human("cli", "alice");
    let client = harness.annotation(&who);
    for kind in FactKind::ALL {
        let policy = priorities(Policy::default().base(kind).combiner());
        let request = decision(OverrideTarget::Kind { kind }, &policy);
        survives(&request);
        assert_eq!(
            PolicyInputMapping::target(&request.target).unwrap(),
            OverrideTarget::Kind { kind }
        );
        let first = client
            .override_arbitration_policy(request.clone())
            .await
            .unwrap()
            .into_owned();
        assert_eq!(first.receipt.claim_id, "");
        assert_eq!(
            client
                .override_arbitration_policy(request.clone())
                .await
                .unwrap()
                .into_owned(),
            first
        );
        let json = RawCall::send(
            &harness.transport,
            &who,
            "/precision.annotation.v1.AnnotationService/OverrideArbitrationPolicy",
            &serde_json::to_string(&request).unwrap(),
        )
        .await
        .unwrap();
        assert_eq!(
            serde_json::from_str::<wire::OverrideArbitrationPolicyResponse>(&json).unwrap(),
            first
        );
    }
    let policy = harness.api.operations().arbitration_policy().unwrap();
    assert_eq!(policy.overrides().len(), FactKind::ALL.len());
    assert!(policy.overrides().iter().all(
        |entry| entry.decided_by() == &harness.api.operations().tracking_level().project(&who)
    ));
    let query = client
        .get_arbitration_policy(wire::GetArbitrationPolicyRequest::default())
        .await
        .unwrap()
        .into_owned();
    survives(&query);
    assert_eq!(query.policy, PolicyMapping::policy(&policy).into());
}

#[tokio::test]
async fn complete_component_targets_keep_full_indices_and_both_image_stages() {
    let harness = Harness::new();
    let who = human("cli", "alice");
    let input = harness.load_small_image(&who).await.parse().unwrap();
    let components = [
        FactComponent::TypeShape {},
        FactComponent::TypeSize {},
        FactComponent::ParameterCount {},
        FactComponent::ParameterList {},
        FactComponent::StackCleanup {},
        FactComponent::Parameter {
            index: precision_abi::ParameterIndex::new(u32::MAX),
        },
        FactComponent::Return {
            index: precision_abi::ReturnIndex::new(u32::MAX),
        },
    ];
    let fields = [
        FieldProperty::Presence,
        FieldProperty::Name,
        FieldProperty::Type,
        FieldProperty::Offset,
        FieldProperty::Size,
    ]
    .map(|property| FactComponent::Field {
        index: FieldIndex::new(u32::MAX),
        property,
    });
    let policy = KindPolicy::builder()
        .combiner(Combiner::PickOne)
        .ranking(Vec::new())
        .build();
    for element in [
        subject(),
        Element::new(input, StageAddress::FileImage(FileOffset::new(0x200))),
        Element::new(
            input,
            StageAddress::RuntimeImage(VirtualAddress::new(0x0040_1000)),
        ),
    ] {
        for component in std::iter::once(None).chain(components.into_iter().chain(fields).map(Some))
        {
            let fact = FactKey::builder()
                .element(element)
                .kind(FactKind::DataType)
                .build();
            let fact = component.map_or(fact, |component| fact.with_component(component));
            let target = OverrideTarget::Fact { fact };
            let request = decision(target, &policy);
            survives(&request);
            assert_eq!(PolicyInputMapping::target(&request.target).unwrap(), target);
            harness
                .annotation(&who)
                .override_arbitration_policy(request)
                .await
                .unwrap();
            assert_eq!(
                harness
                    .api
                    .operations()
                    .arbitration_policy()
                    .unwrap()
                    .for_fact(&fact),
                &policy
            );
        }
    }
}

#[tokio::test]
async fn malformed_policy_shapes_and_enums_never_mutate_the_journal() {
    let harness = Harness::new();
    let who = human("cli", "alice");
    let valid = json!({"target":{"kind":"FACT_KIND_DATA_TYPE"},"policy":{"combiner":"POLICY_COMBINER_PICK_ONE"}});
    let type_ref = json!({"type":{"typeId":TypeId::from_digest([9;32]).to_string()}});
    let mut invalid = vec![
        json!({}),
        json!({"target":{},"policy":valid["policy"]}),
        json!({"target":valid["target"]}),
        json!({"target":valid["target"],"policy":{}}),
    ];
    for target in [
        json!({"kind":0}),
        json!({"kind":999}),
        json!({"fact":{}}),
        json!({"fact":{"subject":type_ref,"kind":0}}),
        json!({"fact":{"subject":type_ref,"kind":"FACT_KIND_DATA_TYPE","component":{}}}),
        json!({"fact":{"subject":type_ref,"kind":"FACT_KIND_DATA_TYPE","component":{"field":{"property":0}}}}),
    ] {
        invalid.push(json!({"target":target,"policy":valid["policy"]}));
    }
    for policy in [
        json!({"combiner":999}),
        json!({"combiner":"POLICY_COMBINER_KEEP_ALL"}),
        json!({"combiner":"POLICY_COMBINER_PICK_ONE","ranking":[{"source":0}]}),
        json!({"combiner":"POLICY_COMBINER_PICK_ONE","ranking":[{"source":999}]}),
        json!({"combiner":"POLICY_COMBINER_PICK_ONE","ranking":[{"source":"SOURCE_CLASS_DEBUG_INFORMATION","evidence":0}]}),
        json!({"combiner":"POLICY_COMBINER_PICK_ONE","ranking":[{"source":"SOURCE_CLASS_DEBUG_INFORMATION","evidence":999}]}),
    ] {
        invalid.push(json!({"target":valid["target"],"policy":policy}));
    }
    let before = harness
        .api
        .operations()
        .project()
        .journal()
        .last_sequence()
        .unwrap();
    for value in invalid {
        let error = RawCall::send(
            &harness.transport,
            &who,
            "/precision.annotation.v1.AnnotationService/OverrideArbitrationPolicy",
            &value.to_string(),
        )
        .await
        .unwrap_err();
        assert_eq!(error.code(), "invalid_argument", "{value}");
        assert_eq!(
            harness.api.operations().arbitration_policy().unwrap(),
            Policy::default()
        );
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
}

#[tokio::test]
async fn policy_origin_and_unknown_address_input_are_refused_without_retained_changes() {
    let harness = Harness::new();
    let policy = KindPolicy::builder()
        .combiner(Combiner::PickOne)
        .ranking(Vec::new())
        .build();
    let request = decision(
        OverrideTarget::Kind {
            kind: FactKind::DataType,
        },
        &policy,
    );
    let error = harness
        .annotation(&llm("mcp", "alice", "exact-model"))
        .override_arbitration_policy(request)
        .await
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::PermissionDenied);
    let target = OverrideTarget::Fact {
        fact: FactKey::builder()
            .element(Element::new(
                precision_binary_model::InputIdentity::of_content(b"missing"),
                StageAddress::RuntimeImage(VirtualAddress::new(1)),
            ))
            .kind(FactKind::DataType)
            .build(),
    };
    let error = harness
        .annotation(&human("cli", "alice"))
        .override_arbitration_policy(decision(target, &policy))
        .await
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::FailedPrecondition);
    assert_eq!(
        harness.api.operations().arbitration_policy().unwrap(),
        Policy::default()
    );
}

#[tokio::test]
async fn duplicate_ranking_entries_consume_the_raw_configured_budget() {
    for (limit, accepted) in [(1, false), (2, true)] {
        let harness = Harness::with_config(
            OperationsConfig::builder()
                .bounds(ResourceBounds::builder().entry_count(limit).build())
                .build(),
        );
        let policy = KindPolicy::builder()
            .combiner(Combiner::PickOne)
            .ranking(vec![RankEntry::any(SourceClass::AnalysisHeuristic); 2])
            .build();
        let request = decision(
            OverrideTarget::Kind {
                kind: FactKind::DataType,
            },
            &policy,
        );
        let result = harness
            .annotation(&human("cli", "alice"))
            .override_arbitration_policy(request.clone())
            .await;
        if accepted {
            result.unwrap();
            assert_eq!(
                harness
                    .api
                    .operations()
                    .arbitration_policy()
                    .unwrap()
                    .overrides()[0]
                    .policy(),
                &policy
            );
        } else {
            assert_eq!(result.unwrap_err().code, ErrorCode::ResourceExhausted);
            assert_eq!(
                harness.api.operations().arbitration_policy().unwrap(),
                Policy::default()
            );
        }
    }
}

#[tokio::test]
async fn canonical_policy_growth_is_admitted_at_the_exact_manifest_budget() {
    let who = human("cli", "alice");
    let target = OverrideTarget::Kind {
        kind: FactKind::DataType,
    };
    let policy = KindPolicy::builder()
        .combiner(Combiner::PickOne)
        .ranking(Vec::new())
        .build();
    let probe = Harness::new();
    let entry = PolicyOverride::builder()
        .target(target)
        .policy(policy.clone())
        .decided_by(probe.api.operations().tracking_level().project(&who))
        .build();
    let expected = Policy::default().with_override(entry).unwrap();
    let expected_manifest = probe
        .api
        .operations()
        .project()
        .manifest()
        .unwrap()
        .with_policy(expected.clone());
    let size = u64::try_from(expected_manifest.to_bytes().unwrap().len()).unwrap();
    for (limit, accepted) in [(size - 1, false), (size, true)] {
        let harness = Harness::with_config(
            OperationsConfig::builder()
                .bounds(
                    ResourceBounds::builder()
                        .project_file_size_bytes(limit)
                        .build(),
                )
                .build(),
        );
        let client = harness.annotation(&who);
        let result = client
            .override_arbitration_policy(decision(target, &policy))
            .await;
        if accepted {
            let receipt = result.unwrap().into_owned();
            assert_eq!(
                harness.api.operations().arbitration_policy().unwrap(),
                expected
            );
            assert_eq!(
                harness
                    .annotation(&human("cli", "bob"))
                    .override_arbitration_policy(decision(target, &policy))
                    .await
                    .unwrap_err()
                    .code,
                ErrorCode::ResourceExhausted
            );
            assert_eq!(
                harness.api.operations().arbitration_policy().unwrap(),
                expected
            );
            assert_eq!(
                client
                    .override_arbitration_policy(decision(target, &policy))
                    .await
                    .unwrap()
                    .into_owned(),
                receipt
            );
        } else {
            assert_eq!(result.unwrap_err().code, ErrorCode::ResourceExhausted);
            assert_eq!(
                harness.api.operations().arbitration_policy().unwrap(),
                Policy::default()
            );
        }
    }
}

#[tokio::test]
async fn policy_history_retains_recorded_tracking_levels_and_undo_redo() {
    for level in [
        precision_attribution::TrackingLevel::Complete,
        precision_attribution::TrackingLevel::Reduced,
        precision_attribution::TrackingLevel::Minimal,
    ] {
        let harness =
            Harness::with_config(OperationsConfig::builder().tracking_level(level).build());
        let who = human("cli", "alice");
        let client = harness.annotation(&who);
        let request = decision(
            OverrideTarget::Kind {
                kind: FactKind::DataType,
            },
            &KindPolicy::builder()
                .combiner(Combiner::PickOne)
                .ranking(Vec::new())
                .build(),
        );
        let response = client
            .override_arbitration_policy(request.clone())
            .await
            .unwrap()
            .into_owned();
        let policy = harness.api.operations().arbitration_policy().unwrap();
        assert_eq!(policy.overrides()[0].decided_by(), &level.project(&who));
        let query = client
            .get_arbitration_policy(wire::GetArbitrationPolicyRequest::default())
            .await
            .unwrap()
            .into_owned();
        assert_eq!(query.policy, PolicyMapping::policy(&policy).into());
        survives(&query);
        client
            .undo(wire::UndoRequest {
                sequence: Some(response.receipt.sequence),
                ..Default::default()
            })
            .await
            .unwrap();
        assert_eq!(
            harness.api.operations().arbitration_policy().unwrap(),
            Policy::default()
        );
        client
            .redo(wire::RedoRequest {
                sequence: Some(response.receipt.sequence),
                ..Default::default()
            })
            .await
            .unwrap();
        assert_eq!(
            harness.api.operations().arbitration_policy().unwrap(),
            policy
        );
    }
}
