use super::support::{NativeSourceFixture, SERVICE};
use crate::support::{Harness, human};
use buffa::Message;
use connectrpc::{CodecFormat, ErrorCode};
use precision_contract::precision::analysis::v1 as wire;
use precision_journal::PublicationOutcome;

fn source_client(
    fixture: &NativeSourceFixture,
    codec: CodecFormat,
) -> wire::NativeAnalysisServiceClient<precision_transport::LocalTransport> {
    wire::NativeAnalysisServiceClient::new(
        fixture.harness.transport.clone(),
        Harness::config(&human("source-reader", "alice")).with_codec_format(codec),
    )
}

async fn metadata(
    client: &wire::NativeAnalysisServiceClient<precision_transport::LocalTransport>,
    namespace: &str,
    source: wire::NativeNamespaceSource,
) -> wire::NativeNamespaceProduction {
    let page = client
        .list_native_namespaces_from_source(wire::ListNativeNamespacesRequest {
            source: source.into(),
            ..Default::default()
        })
        .await
        .unwrap()
        .into_owned();
    assert_eq!(page.source.as_known(), Some(source));
    let row = page
        .namespaces
        .into_iter()
        .find(|row| row.namespace_id == namespace)
        .unwrap();
    let Some(wire::native_namespace_summary::Availability::Available(production)) =
        row.availability
    else {
        panic!("expected available source")
    };
    *production
}

#[tokio::test]
async fn metadata_fit_uses_exact_codec_capacity_and_resumes_after_oversized_item() {
    let fixture = NativeSourceFixture::new();
    for codec in [CodecFormat::Proto, CodecFormat::Json] {
        let client = source_client(&fixture, codec);
        let request = wire::ListNativeNamespacesRequest {
            source: wire::NativeNamespaceSource::Observed.into(),
            page_size: 1,
            ..Default::default()
        };
        let complete = client
            .list_native_namespaces_from_source(request.clone())
            .await
            .unwrap()
            .into_owned();
        assert_eq!(complete.namespaces.len(), 1);
        assert_ne!(complete.next_page_token.len(), 0);
        let exact = match codec {
            CodecFormat::Proto => u64::from(complete.try_encoded_len().unwrap()),
            CodecFormat::Json => serde_json::to_vec(&complete).unwrap().len() as u64,
            _ => panic!("a case this test does not drive"),
        };
        let at_cap = client
            .list_native_namespaces_from_source(wire::ListNativeNamespacesRequest {
                max_page_bytes: Some(exact),
                ..request.clone()
            })
            .await
            .unwrap()
            .into_owned();
        assert_eq!(at_cap, complete);
        let refused = client
            .list_native_namespaces_from_source(wire::ListNativeNamespacesRequest {
                max_page_bytes: Some(exact - 1),
                ..request.clone()
            })
            .await
            .unwrap()
            .into_owned();
        assert_eq!(refused.namespaces.len(), 0);
        assert_eq!(refused.refusals.len(), 1);
        assert_ne!(refused.next_page_token.len(), 0);
        let continued = client
            .list_native_namespaces_from_source(wire::ListNativeNamespacesRequest {
                page_token: refused.next_page_token,
                ..request
            })
            .await
            .unwrap()
            .into_owned();
        assert_ne!(continued.namespaces.len(), 0);
        assert_ne!(
            continued.namespaces[0].namespace_id,
            refused.refusals[0].item_id
        );
    }
}

#[expect(
    clippy::too_many_lines,
    reason = "one scenario walked step by step, its order being what it checks"
)]
fn assert_metadata(
    production: &wire::NativeNamespaceProduction,
    expected: &precision_journal::NamespaceSummary,
) {
    assert_eq!(
        production.content_digest,
        expected.content_digest.to_string()
    );
    assert_eq!(
        production.qualification_mapping,
        expected
            .qualification_mapping
            .map(|value| value.to_string())
    );
    assert_eq!(production.bytes, expected.bytes);
    assert_eq!(production.bytes_verified, expected.bytes_verified);
    assert_eq!(
        [
            production.claim_rows,
            production.read_rows,
            production.reference_rows,
            production.return_read_rows,
            production.return_query_rows,
            production.refusal_rows
        ],
        [
            expected.claim_rows,
            expected.read_rows,
            expected.reference_rows,
            expected.return_read_rows,
            expected.return_query_rows,
            expected.refusal_rows
        ]
    );
    assert_eq!(
        production.recipe.request.input,
        expected.recipe.request.input.to_string()
    );
    assert_eq!(
        production.recipe.request.producer.name,
        expected.recipe.request.producer.name().as_str()
    );
    assert_eq!(
        production.recipe.request.producer.version,
        expected.recipe.request.producer.version().as_str()
    );
    assert_eq!(
        production.recipe.request.entry_points,
        expected
            .recipe
            .request
            .additional_entries
            .iter()
            .map(|entry| entry.get())
            .collect::<Vec<_>>()
    );
    assert_eq!(
        production.recipe.request.minimum_string_characters,
        expected.recipe.request.minimum_string_characters
    );
    assert_eq!(
        production.recipe.identity.input,
        expected.recipe.identity.input().to_string()
    );
    assert_eq!(
        production.recipe.identity.producer.name,
        expected.recipe.identity.producer().name().as_str()
    );
    assert_eq!(
        production.recipe.identity.producer.version,
        expected.recipe.identity.producer().version().as_str()
    );
    assert_eq!(
        production.recipe.identity.configuration,
        expected
            .recipe
            .identity
            .configuration()
            .identity()
            .to_string()
    );
    let expected_stage = match expected.recipe.stage {
        precision_binary_model::ImageStage::FileImage => {
            precision_contract::precision::location::v1::ImageStage::FileImage
        }
        precision_binary_model::ImageStage::RuntimeImage => {
            precision_contract::precision::location::v1::ImageStage::RuntimeImage
        }
    };
    assert_eq!(production.recipe.stage.as_known(), Some(expected_stage));
    assert_eq!(
        production.recipe.mapping,
        expected.recipe.mapping.to_string()
    );
    assert_eq!(
        production.recipe.artifact,
        expected.recipe.artifact.as_str()
    );
    assert_eq!(
        production.recipe.qualification,
        expected.recipe.qualification.to_string()
    );
    assert_provider(&production.recipe.load_origin, &expected.recipe.load_origin);
    assert_provider(&production.recipe.decoder, &expected.recipe.decoder);
    assert_eq!(
        production.recipe.metadata.is_set(),
        expected.recipe.metadata.is_some()
    );
    if let Some(provider) = &expected.recipe.metadata {
        assert_provider(&production.recipe.metadata, provider);
    }
    assert_eq!(
        production
            .recipe
            .bounds
            .iter()
            .map(|limit| (limit.name.as_str(), limit.unit.as_str(), limit.limit))
            .collect::<Vec<_>>(),
        expected
            .recipe
            .bounds
            .iter()
            .map(|(bound, limit)| (bound.name(), bound.unit().name(), limit.value()))
            .collect::<Vec<_>>()
    );
    assert_eq!(production.recipe.scope.len(), expected.recipe.scope.len());
    for (actual, expected) in production.recipe.scope.iter().zip(&expected.recipe.scope) {
        match (&actual.scope, expected) {
            (
                Some(wire::native_output_scope::Scope::Address(actual)),
                precision_claims::OutputScope::Address {
                    input,
                    stage,
                    kinds,
                },
            ) => {
                assert_eq!(actual.input, input.to_string());
                let expected_stage = match stage {
                    precision_binary_model::ImageStage::FileImage => {
                        precision_contract::precision::location::v1::ImageStage::FileImage
                    }
                    precision_binary_model::ImageStage::RuntimeImage => {
                        precision_contract::precision::location::v1::ImageStage::RuntimeImage
                    }
                };
                assert_eq!(actual.stage.as_known(), Some(expected_stage));
                assert_eq!(
                    actual
                        .kinds
                        .iter()
                        .map(|kind| kind.as_known().unwrap())
                        .collect::<Vec<_>>(),
                    kinds
                        .iter()
                        .copied()
                        .map(wire_fact_kind)
                        .collect::<Vec<_>>()
                );
            }
            (
                Some(wire::native_output_scope::Scope::Types(actual)),
                precision_claims::OutputScope::Types { types, kinds },
            ) => {
                assert_eq!(
                    actual.type_ids,
                    types.iter().map(ToString::to_string).collect::<Vec<_>>()
                );
                assert_eq!(
                    actual
                        .kinds
                        .iter()
                        .map(|kind| kind.as_known().unwrap())
                        .collect::<Vec<_>>(),
                    kinds
                        .iter()
                        .copied()
                        .map(wire_fact_kind)
                        .collect::<Vec<_>>()
                );
            }
            _ => panic!("scope kind differs"),
        }
    }
    assert_eq!(
        production.read_revision.is_set(),
        expected.read_revision.is_some()
    );
    if let Some(revision) = expected.read_revision {
        assert_eq!(
            (
                production.read_revision.canonical,
                production.read_revision.derived
            ),
            (revision.canonical.get(), revision.derived.get())
        );
        assert_eq!(
            production.read_revision.incarnation,
            revision.incarnation.to_string()
        );
        assert_eq!(production.read_revision.view, revision.view.to_string());
    }
    assert_eq!(
        production.producing_resources.is_set(),
        expected.producing_resources.is_some()
    );
    if let Some(resources) = &expected.producing_resources {
        assert_eq!(
            production
                .producing_resources
                .bounds
                .iter()
                .map(|limit| (limit.name.as_str(), limit.unit.as_str(), limit.limit))
                .collect::<Vec<_>>(),
            resources
                .iter()
                .map(|(bound, limit)| (bound.name(), bound.unit().name(), limit.value()))
                .collect::<Vec<_>>()
        );
    }
}

fn wire_fact_kind(
    kind: precision_claims::FactKind,
) -> precision_contract::precision::annotation::v1::FactKind {
    use precision_claims::FactKind as Source;
    use precision_contract::precision::annotation::v1::FactKind as Target;
    match kind {
        Source::Name => Target::Name,
        Source::Comment => Target::Comment,
        Source::NoReturn => Target::NoReturn,
        Source::FunctionBoundaries => Target::FunctionBoundaries,
        Source::CallTargets => Target::CallTargets,
        Source::CrossReferences => Target::CrossReferences,
        Source::SwitchLayout => Target::SwitchLayout,
        Source::SwitchTargets => Target::SwitchTargets,
        Source::CallingConvention => Target::CallingConvention,
        Source::Prototype => Target::Prototype,
        Source::DataType => Target::DataType,
    }
}

fn assert_provider(
    actual: &wire::NativeProviderDescriptor,
    expected: &precision_reproducibility::ProviderDescriptor,
) {
    assert_eq!(actual.name, expected.name.as_str());
    assert_eq!(actual.version, expected.version.as_str());
    assert_eq!(actual.artifact, expected.artifact.as_str());
    assert_eq!(
        actual.configuration,
        expected.configuration.identity().to_string()
    );
    assert_eq!(
        actual.frozen_inputs,
        expected
            .frozen_inputs
            .iter()
            .map(|input| input.identity().to_string())
            .collect::<Vec<_>>()
    );
    assert_eq!(
        actual.declared_semantics.as_deref(),
        expected
            .declared_semantics
            .as_ref()
            .map(precision_reproducibility::ProviderVersion::as_str)
    );
}

async fn claims(
    client: &wire::NativeAnalysisServiceClient<precision_transport::LocalTransport>,
    namespace: &str,
    source: wire::NativeNamespaceSource,
) -> Vec<precision_contract::precision::annotation::v1::ClaimRecord> {
    let mut token = String::new();
    let mut rows = Vec::new();
    loop {
        let page = client
            .list_native_namespace_claims_from_source(wire::ListNativeNamespaceClaimsRequest {
                namespace_id: namespace.to_owned(),
                source: source.into(),
                page_size: 1,
                page_token: token,
                ..Default::default()
            })
            .await
            .unwrap()
            .into_owned();
        assert_eq!(page.source.as_known(), Some(source));
        assert_eq!(
            page.availability.as_known(),
            Some(wire::NativeSourceAvailability::Available)
        );
        assert_eq!(page.refusals.len(), 0);
        rows.extend(page.claims);
        token = page.next_page_token;
        if token.is_empty() {
            return rows;
        }
    }
}

async fn evidence(
    client: &wire::NativeAnalysisServiceClient<precision_transport::LocalTransport>,
    namespace: &str,
    source: wire::NativeNamespaceSource,
    kind: wire::NativeEvidenceKind,
) -> Vec<wire::NativeEvidenceRow> {
    let mut token = String::new();
    let mut rows = Vec::new();
    loop {
        let page = client
            .list_native_namespace_evidence_from_source(wire::ListNativeNamespaceEvidenceRequest {
                namespace_id: namespace.to_owned(),
                source: source.into(),
                kind: kind.into(),
                page_size: 1,
                page_token: token,
                ..Default::default()
            })
            .await
            .unwrap()
            .into_owned();
        assert_eq!(page.source.as_known(), Some(source));
        assert_eq!(
            page.availability.as_known(),
            Some(wire::NativeSourceAvailability::Available)
        );
        assert_eq!(page.refusals.len(), 0);
        rows.extend(page.rows);
        token = page.next_page_token;
        if token.is_empty() {
            return rows;
        }
    }
}

#[tokio::test]
#[expect(
    clippy::too_many_lines,
    reason = "one scenario walked step by step, its order being what it checks"
)]
async fn source_pages_inspect_all_six_positive_payload_kinds_and_preserve_the_confirmed_edition() {
    for codec in [CodecFormat::Proto, CodecFormat::Json] {
        let fixture = NativeSourceFixture::new();
        let client = source_client(&fixture, codec);
        let namespace = fixture.namespace.identity().to_string();
        let confirmed = wire::NativeNamespaceSource::Confirmed;
        let observed = wire::NativeNamespaceSource::Observed;
        let summary = fixture
            .harness
            .api
            .operations()
            .project()
            .journal()
            .namespace_summaries_page(None, None, usize::MAX)
            .unwrap()
            .continue_value()
            .expect("test operation completed")
            .items
            .into_iter()
            .find(|row| row.namespace == fixture.namespace)
            .unwrap();
        let before_claims = claims(&client, &namespace, confirmed).await;
        let before_metadata = metadata(&client, &namespace, confirmed).await;
        assert_metadata(&before_metadata, &summary);
        assert_metadata(&metadata(&client, &namespace, observed).await, &summary);
        let metadata_first = client
            .list_native_namespaces_from_source(wire::ListNativeNamespacesRequest {
                source: confirmed.into(),
                page_size: 1,
                ..Default::default()
            })
            .await
            .unwrap()
            .into_owned();
        assert_ne!(metadata_first.next_page_token.len(), 0);
        let cross_metadata = client
            .list_native_namespaces_from_source(wire::ListNativeNamespacesRequest {
                source: observed.into(),
                page_size: 1,
                page_token: metadata_first.next_page_token.clone(),
                ..Default::default()
            })
            .await
            .unwrap_err();
        assert_eq!(cross_metadata.code, ErrorCode::InvalidArgument);
        assert_ne!(before_claims.len(), 0);
        assert_eq!(before_claims.len() as u64, summary.claim_rows);
        let kinds = [
            wire::NativeEvidenceKind::Read,
            wire::NativeEvidenceKind::Reference,
            wire::NativeEvidenceKind::ReturnRead,
            wire::NativeEvidenceKind::ReturnQuery,
            wire::NativeEvidenceKind::Refusal,
        ];
        let mut before_evidence = Vec::new();
        for (kind, expected) in kinds.into_iter().zip([
            summary.read_rows,
            summary.reference_rows,
            summary.return_read_rows,
            summary.return_query_rows,
            summary.refusal_rows,
        ]) {
            let rows = evidence(&client, &namespace, confirmed, kind).await;
            assert!(!rows.is_empty(), "the fixture must populate {kind:?}");
            assert_eq!(rows.len() as u64, expected);
            assert_eq!(evidence(&client, &namespace, observed, kind).await, rows);
            before_evidence.push(rows);
        }
        let request = wire::ListNativeNamespaceClaimsRequest {
            namespace_id: namespace.clone(),
            page_size: 1,
            source: confirmed.into(),
            ..Default::default()
        };
        let first_confirmed = client
            .list_native_namespace_claims_from_source(request.clone())
            .await
            .unwrap()
            .into_owned();
        assert_ne!(first_confirmed.next_page_token.len(), 0);
        let first_observed = client
            .list_native_namespace_claims_from_source(wire::ListNativeNamespaceClaimsRequest {
                source: observed.into(),
                ..request.clone()
            })
            .await
            .unwrap()
            .into_owned();
        assert_ne!(first_observed.next_page_token.len(), 0);
        assert!(matches!(
            fixture.publish(0x30),
            PublicationOutcome::Excluded { .. }
        ));
        let after = fixture
            .harness
            .api
            .operations()
            .project()
            .journal()
            .namespace_summaries_page(None, None, usize::MAX)
            .unwrap()
            .continue_value()
            .expect("test operation completed")
            .items
            .into_iter()
            .find(|row| row.namespace == fixture.namespace)
            .unwrap();
        assert_ne!(after.content_digest, summary.content_digest);
        let stale_metadata = client
            .list_native_namespaces_from_source(wire::ListNativeNamespacesRequest {
                source: confirmed.into(),
                page_size: 1,
                page_token: metadata_first.next_page_token,
                ..Default::default()
            })
            .await
            .unwrap_err();
        assert_eq!(stale_metadata.code, ErrorCode::Aborted);
        assert_eq!(
            metadata(&client, &namespace, confirmed).await,
            before_metadata
        );
        assert_metadata(&metadata(&client, &namespace, observed).await, &after);
        assert_eq!(claims(&client, &namespace, confirmed).await, before_claims);
        assert_eq!(claims(&client, &namespace, observed).await, before_claims);
        let stale = client
            .list_native_namespace_claims_from_source(wire::ListNativeNamespaceClaimsRequest {
                source: observed.into(),
                page_token: first_observed.next_page_token,
                ..request.clone()
            })
            .await
            .unwrap_err();
        assert_eq!(stale.code, ErrorCode::Aborted);
        client
            .list_native_namespace_claims_from_source(wire::ListNativeNamespaceClaimsRequest {
                page_token: first_confirmed.next_page_token.clone(),
                ..request.clone()
            })
            .await
            .unwrap();
        let cross_role = client
            .list_native_namespace_claims_from_source(wire::ListNativeNamespaceClaimsRequest {
                source: observed.into(),
                page_token: first_confirmed.next_page_token,
                ..request
            })
            .await
            .unwrap_err();
        assert_eq!(cross_role.code, ErrorCode::InvalidArgument);
        for (kind, before) in kinds.into_iter().zip(before_evidence) {
            assert_eq!(evidence(&client, &namespace, confirmed, kind).await, before);
            let actual = evidence(&client, &namespace, observed, kind).await;
            if kind == wire::NativeEvidenceKind::Refusal {
                assert_ne!(actual, before);
            } else {
                assert_eq!(actual, before);
            }
        }
        let default = client
            .list_native_namespace_claims_from_source(wire::ListNativeNamespaceClaimsRequest {
                namespace_id: namespace.clone(),
                page_size: 1,
                ..Default::default()
            })
            .await
            .unwrap()
            .into_owned();
        let explicit = client
            .list_native_namespace_claims_from_source(wire::ListNativeNamespaceClaimsRequest {
                namespace_id: namespace,
                page_size: 1,
                source: observed.into(),
                ..Default::default()
            })
            .await
            .unwrap()
            .into_owned();
        assert_eq!(default, explicit);
    }
}

#[tokio::test]
#[expect(
    clippy::too_many_lines,
    reason = "one scenario walked step by step, its order being what it checks"
)]
async fn unavailable_and_empty_confirmed_sources_are_distinct_in_both_response_codecs() {
    let fixture = NativeSourceFixture::new();
    let pending = fixture.pending_namespace().identity().to_string();
    let empty = fixture.empty_namespace().identity().to_string();
    for codec in [CodecFormat::Proto, CodecFormat::Json] {
        let client = source_client(&fixture, codec);
        let listing = client
            .list_native_namespaces_from_source(wire::ListNativeNamespacesRequest {
                source: wire::NativeNamespaceSource::Confirmed.into(),
                ..Default::default()
            })
            .await
            .unwrap()
            .into_owned();
        let pending_summary = listing
            .namespaces
            .iter()
            .find(|row| row.namespace_id == pending)
            .unwrap();
        assert!(matches!(
            &pending_summary.availability,
            Some(wire::native_namespace_summary::Availability::Unavailable(
                true
            ))
        ));
        let empty_summary = listing
            .namespaces
            .iter()
            .find(|row| row.namespace_id == empty)
            .unwrap();
        let Some(wire::native_namespace_summary::Availability::Available(empty_production)) =
            &empty_summary.availability
        else {
            panic!("empty source unavailable")
        };
        assert_eq!(
            [
                empty_production.claim_rows,
                empty_production.read_rows,
                empty_production.reference_rows,
                empty_production.return_read_rows,
                empty_production.return_query_rows,
                empty_production.refusal_rows
            ],
            [0; 6]
        );
        for (namespace, availability) in [
            (&pending, wire::NativeSourceAvailability::Unavailable),
            (&empty, wire::NativeSourceAvailability::Available),
        ] {
            let request = wire::ListNativeNamespaceClaimsRequest {
                namespace_id: namespace.clone(),
                source: wire::NativeNamespaceSource::Confirmed.into(),
                ..Default::default()
            };
            let page = client
                .list_native_namespace_claims_from_source(request.clone())
                .await
                .unwrap()
                .into_owned();
            assert_eq!(
                page.source.as_known(),
                Some(wire::NativeNamespaceSource::Confirmed)
            );
            assert_eq!(page.availability.as_known(), Some(availability));
            assert!(
                page.claims.is_empty()
                    && page.refusals.is_empty()
                    && page.next_page_token.is_empty()
            );
            let exact = match codec {
                CodecFormat::Proto => connectrpc::codec::encode_proto(&page).unwrap().len(),
                CodecFormat::Json => connectrpc::codec::encode_json(&page).unwrap().len(),
                _ => panic!("only the two supported unary codecs are tested"),
            };
            assert!(exact > 1);
            let fitted = client
                .list_native_namespace_claims_from_source(wire::ListNativeNamespaceClaimsRequest {
                    max_page_bytes: Some(exact as u64),
                    ..request.clone()
                })
                .await
                .unwrap()
                .into_owned();
            assert_eq!(fitted, page);
            assert_eq!(
                client
                    .list_native_namespace_claims_from_source(
                        wire::ListNativeNamespaceClaimsRequest {
                            max_page_bytes: Some((exact - 1) as u64),
                            ..request
                        }
                    )
                    .await
                    .unwrap_err()
                    .code,
                ErrorCode::ResourceExhausted
            );
            for kind in [
                wire::NativeEvidenceKind::Read,
                wire::NativeEvidenceKind::Reference,
                wire::NativeEvidenceKind::ReturnRead,
                wire::NativeEvidenceKind::ReturnQuery,
                wire::NativeEvidenceKind::Refusal,
            ] {
                let page = client
                    .list_native_namespace_evidence_from_source(
                        wire::ListNativeNamespaceEvidenceRequest {
                            namespace_id: namespace.clone(),
                            kind: kind.into(),
                            source: wire::NativeNamespaceSource::Confirmed.into(),
                            ..Default::default()
                        },
                    )
                    .await
                    .unwrap()
                    .into_owned();
                assert_eq!(page.availability.as_known(), Some(availability));
                assert!(
                    page.rows.is_empty()
                        && page.refusals.is_empty()
                        && page.next_page_token.is_empty()
                );
            }
        }
        let first = client
            .list_native_namespace_evidence_from_source(wire::ListNativeNamespaceEvidenceRequest {
                namespace_id: fixture.namespace.identity().to_string(),
                kind: wire::NativeEvidenceKind::Read.into(),
                source: wire::NativeNamespaceSource::Observed.into(),
                page_size: 1,
                ..Default::default()
            })
            .await
            .unwrap()
            .into_owned();
        assert_ne!(first.next_page_token.len(), 0);
        for (namespace, source, kind) in [
            (
                pending.clone(),
                wire::NativeNamespaceSource::Confirmed,
                wire::NativeEvidenceKind::Read,
            ),
            (
                fixture.namespace.identity().to_string(),
                wire::NativeNamespaceSource::Observed,
                wire::NativeEvidenceKind::Reference,
            ),
        ] {
            let error = client
                .list_native_namespace_evidence_from_source(
                    wire::ListNativeNamespaceEvidenceRequest {
                        namespace_id: namespace,
                        source: source.into(),
                        kind: kind.into(),
                        page_token: first.next_page_token.clone(),
                        ..Default::default()
                    },
                )
                .await
                .unwrap_err();
            assert_eq!(error.code, ErrorCode::InvalidArgument);
        }
    }
}

#[tokio::test]
async fn undefined_sources_and_removed_method_paths_refuse_at_the_api_boundary() {
    let fixture = NativeSourceFixture::new();
    let who = human("source-validation", "alice");
    for method in [
        "ListNativeNamespacesFromSource",
        "ListNativeNamespaceClaimsFromSource",
        "ListNativeNamespaceEvidenceFromSource",
    ] {
        let mut value = if method == "ListNativeNamespacesFromSource" {
            serde_json::json!({"source": 99})
        } else {
            serde_json::json!({"namespaceId": fixture.namespace.identity().to_string(), "source": 99})
        };
        if method == "ListNativeNamespaceEvidenceFromSource" {
            value["kind"] = 1.into();
        }
        let body = value.to_string();
        let error = precision_api::RawCall::send(
            &fixture.harness.transport,
            &who,
            &format!("{SERVICE}/{method}"),
            &body,
        )
        .await
        .unwrap_err();
        assert_eq!(error.code(), "invalid_argument");
    }
    for codec in [CodecFormat::Proto, CodecFormat::Json] {
        let client = source_client(&fixture, codec);
        let request: wire::ListNativeNamespaceClaimsRequest = serde_json::from_value(
            serde_json::json!({"namespaceId": fixture.namespace.identity().to_string(), "source": 99}),
        )
        .unwrap();
        assert_eq!(
            client
                .list_native_namespace_claims_from_source(request)
                .await
                .unwrap_err()
                .code,
            ErrorCode::InvalidArgument
        );
        let request: wire::ListNativeNamespaceEvidenceRequest = serde_json::from_value(
            serde_json::json!({"namespaceId": fixture.namespace.identity().to_string(), "kind": 1, "source": 99})).unwrap();
        assert_eq!(
            client
                .list_native_namespace_evidence_from_source(request)
                .await
                .unwrap_err()
                .code,
            ErrorCode::InvalidArgument
        );
    }
    for method in [
        "ListNativeNamespaces",
        "ListNativeNamespaceClaims",
        "ListNativeNamespaceEvidence",
    ] {
        let error = precision_api::RawCall::send(
            &fixture.harness.transport,
            &who,
            &format!("{SERVICE}/{method}"),
            "{}",
        )
        .await
        .unwrap_err();
        assert_eq!(error.code(), "unimplemented");
    }
}
