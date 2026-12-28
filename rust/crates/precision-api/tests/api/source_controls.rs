//! Typed source activation controls and original decider history through both codecs.
use crate::support::{Harness, human, llm, survives};
use connectrpc::ErrorCode;
use precision_api::{PolicyMapping, RawCall, SourceControlMapping};
use precision_attribution::TrackingLevel;
use precision_claims::{
    FactKind, OverrideTarget, Policy, SourceActivation, SourceClass, SourceSelector,
};
use precision_contract::precision::annotation::v1 as wire;
use precision_operations::OperationsConfig;
use serde_json::json;

fn request(
    selector: &SourceSelector,
    activation: SourceActivation,
) -> wire::SetSourceActivationRequest {
    wire::SetSourceActivationRequest {
        selector: SourceControlMapping::selector(selector).into(),
        activation: SourceControlMapping::activation(activation).into(),
        ..Default::default()
    }
}

#[tokio::test]
async fn source_activation_history_preserves_every_source_decider_and_explicit_state() {
    for level in [
        TrackingLevel::Complete,
        TrackingLevel::Reduced,
        TrackingLevel::Minimal,
    ] {
        let harness =
            Harness::with_config(OperationsConfig::builder().tracking_level(level).build());
        let who = human("mcp", "reviewer");
        let client = harness.annotation(&who);
        for source in SourceClass::ALL {
            let selector = SourceSelector::builder()
                .source(source)
                .target(OverrideTarget::Kind {
                    kind: FactKind::DataType,
                })
                .build();
            for activation in [SourceActivation::Disabled, SourceActivation::Enabled] {
                let request = request(&selector, activation);
                survives(&request);
                let first = client
                    .set_source_activation(request.clone())
                    .await
                    .unwrap()
                    .into_owned();
                assert_eq!(first.receipt.claim_id, "");
                assert_eq!(
                    client
                        .set_source_activation(request.clone())
                        .await
                        .unwrap()
                        .into_owned(),
                    first
                );
                let json = RawCall::send(
                    &harness.transport,
                    &who,
                    "/precision.annotation.v1.AnnotationService/SetSourceActivation",
                    &serde_json::to_string(&request).unwrap(),
                )
                .await
                .unwrap();
                assert_eq!(
                    serde_json::from_str::<wire::SetSourceActivationResponse>(&json).unwrap(),
                    first
                );
            }
        }
        let policy = harness.api.operations().arbitration_policy().unwrap();
        assert_eq!(policy.source_overrides().len(), SourceClass::ALL.len() * 2);
        for source in SourceClass::ALL {
            let entries: Vec<_> = policy
                .source_overrides()
                .iter()
                .filter(|entry| entry.selector().source() == source)
                .collect();
            assert_eq!(entries.len(), 2);
            assert_eq!(entries[0].activation(), SourceActivation::Disabled);
            assert_eq!(entries[1].activation(), SourceActivation::Enabled);
            for entry in entries {
                assert_eq!(entry.decided_by(), &level.project(&who));
            }
        }
        let query = client
            .get_arbitration_policy(wire::GetArbitrationPolicyRequest::default())
            .await
            .unwrap()
            .into_owned();
        survives(&query);
        assert_eq!(
            query.policy.source_overrides.len(),
            SourceClass::ALL.len() * 2
        );
        assert_eq!(query.policy, PolicyMapping::policy(&policy).into());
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
            query
        );
    }
}

#[tokio::test]
async fn malformed_selectors_and_nonhuman_source_controls_never_mutate_the_journal() {
    let harness = Harness::new();
    let who = human("cli", "reviewer");
    let source = "SOURCE_CLASS_DEBUG_INFORMATION";
    let activation = "SOURCE_ACTIVATION_DISABLED";
    let invalid = [
        json!({}),
        json!({"activation":activation}),
        json!({"selector":{"source":source}}),
        json!({"selector":{},"activation":activation}),
        json!({"selector":{"source":999},"activation":activation}),
        json!({"selector":{"source":source},"activation":999}),
        json!({"selector":{"source":source,"producer":""},"activation":activation}),
        json!({"selector":{"source":source,"version":""},"activation":activation}),
        json!({"selector":{"source":source,"producer":"é".repeat(65)},"activation":activation}),
        json!({"selector":{"source":source,"version":"v".repeat(65)},"activation":activation}),
        json!({"selector":{"source":source,"producer":"invalid\nproducer"},"activation":activation}),
        json!({"selector":{"source":source,"target":{}},"activation":activation}),
        json!({"selector":{"source":source,"target":{"kind":999}},"activation":activation}),
    ];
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
            "/precision.annotation.v1.AnnotationService/SetSourceActivation",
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
    let selector = SourceSelector::builder()
        .source(SourceClass::DebugInformation)
        .build();
    let error = harness
        .annotation(&llm("mcp", "model", "exact-model"))
        .set_source_activation(request(&selector, SourceActivation::Disabled))
        .await
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::PermissionDenied);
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
    assert_eq!(
        harness.api.operations().arbitration_policy().unwrap(),
        Policy::default()
    );
}

fn field_evidence(harness: &Harness) -> (precision_claims::Element, precision_claims::Claim) {
    use precision_binary_model::BitCount;
    use precision_claims::{DataTypeAssertion, Element, FactValue};
    use precision_types::{FieldIndex, TypeId};
    let subject = Element::Type {
        type_id: TypeId::from_digest([13; 32]),
    };
    for (index, bits, actor) in [
        (0, 8, human("cli", "alice")),
        (0, 16, llm("mcp", "model", "exact-model")),
        (1, 32, human("cli", "alice")),
    ] {
        harness
            .api
            .operations()
            .decide_fact(
                subject,
                FactValue::DataType {
                    assertion: DataTypeAssertion::FieldSize {
                        index: FieldIndex::new(index),
                        bits: BitCount::new(bits),
                    },
                },
                &actor,
            )
            .unwrap()
            .continue_value()
            .expect("test operation completed");
    }
    let claim = harness.api.operations().claims(subject).unwrap().continue_value().expect("test operation completed").into_iter().find(|claim| claim.content().source()==SourceClass::HumanDecision && matches!(claim.content().value(), FactValue::DataType {assertion: DataTypeAssertion::FieldSize {index,..}} if index.get()==0)).unwrap();
    (subject, claim)
}

fn claim_version_selector(
    claim: &precision_claims::Claim,
    version: precision_claims::ProducerVersion,
) -> SourceSelector {
    SourceSelector::builder()
        .source(SourceClass::HumanDecision)
        .producer(claim.content().producer().name().clone())
        .version(version)
        .target(OverrideTarget::Fact {
            fact: claim.content().fact(),
        })
        .build()
}

#[tokio::test]
async fn exact_producer_version_and_field_controls_preserve_claims_and_public_undo() {
    use precision_api::ElementMapping;
    use precision_claims::ProducerVersion;
    let harness = Harness::new();
    let who = human("mcp", "reviewer");
    let client = harness.annotation(&who);
    let (subject, claim) = field_evidence(&harness);
    let facts = wire::GetFactsRequest {
        subject: ElementMapping::subject_reference(subject).into(),
        ..Default::default()
    };
    let claims = wire::GetClaimsRequest {
        subject: ElementMapping::subject_reference(subject).into(),
        ..Default::default()
    };
    let originals = client
        .get_claims(claims.clone())
        .await
        .unwrap()
        .into_owned();
    let before = client.get_facts(facts.clone()).await.unwrap().into_owned();
    let wrong = claim_version_selector(&claim, ProducerVersion::new("another-version").unwrap());
    client
        .set_source_activation(request(&wrong, SourceActivation::Disabled))
        .await
        .unwrap();
    assert_eq!(
        client.get_facts(facts.clone()).await.unwrap().into_owned(),
        before
    );
    let selector = claim_version_selector(&claim, claim.content().producer().version().clone());
    let receipt = client
        .set_source_activation(request(&selector, SourceActivation::Disabled))
        .await
        .unwrap()
        .into_owned();
    let after = client.get_facts(facts.clone()).await.unwrap().into_owned();
    assert_ne!(after, before);
    survives(&after);
    assert_eq!(
        client
            .get_claims(claims.clone())
            .await
            .unwrap()
            .into_owned(),
        originals
    );
    assert_eq!(
        client
            .set_source_activation(request(&selector, SourceActivation::Disabled))
            .await
            .unwrap()
            .into_owned(),
        receipt
    );
    client
        .undo(wire::UndoRequest {
            sequence: Some(receipt.receipt.sequence),
            ..Default::default()
        })
        .await
        .unwrap();
    assert_eq!(
        client.get_facts(facts.clone()).await.unwrap().into_owned(),
        before
    );
    client
        .redo(wire::RedoRequest {
            sequence: Some(receipt.receipt.sequence),
            ..Default::default()
        })
        .await
        .unwrap();
    assert_eq!(
        client.get_facts(facts.clone()).await.unwrap().into_owned(),
        after
    );
    client
        .set_source_activation(request(&selector, SourceActivation::Enabled))
        .await
        .unwrap();
    assert_eq!(client.get_facts(facts).await.unwrap().into_owned(), before);
    assert_eq!(
        client.get_claims(claims).await.unwrap().into_owned(),
        originals
    );
    let query = client
        .get_arbitration_policy(wire::GetArbitrationPolicyRequest::default())
        .await
        .unwrap()
        .into_owned();
    assert_eq!(query.policy.source_overrides.len(), 3);
    assert_eq!(
        query.policy.source_overrides[1].selector,
        SourceControlMapping::selector(&selector).into()
    );
}

#[tokio::test]
async fn source_control_canonical_growth_is_admitted_at_the_exact_manifest_budget() {
    use precision_claims::SourceActivationOverride;
    use precision_resource_bounds::ResourceBounds;
    let who = human("cli", "reviewer");
    let selector = SourceSelector::builder()
        .source(SourceClass::ForeignImport)
        .build();
    let probe = Harness::new();
    let entry = SourceActivationOverride::builder()
        .selector(selector.clone())
        .activation(SourceActivation::Disabled)
        .decided_by(probe.api.operations().tracking_level().project(&who))
        .build();
    let expected = Policy::default().with_source_override(entry);
    let manifest = probe
        .api
        .operations()
        .project()
        .manifest()
        .unwrap()
        .with_policy(expected.clone());
    let size = manifest.to_bytes().unwrap().len() as u64;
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
        let before = harness
            .api
            .operations()
            .project()
            .journal()
            .last_sequence()
            .unwrap();
        let client = harness.annotation(&who);
        let result = client
            .set_source_activation(request(&selector, SourceActivation::Disabled))
            .await;
        if accepted {
            let receipt = result.unwrap().into_owned();
            assert_eq!(
                harness.api.operations().arbitration_policy().unwrap(),
                expected
            );
            assert_eq!(
                client
                    .set_source_activation(request(&selector, SourceActivation::Disabled))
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
}
