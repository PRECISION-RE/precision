mod memory_refusal;
pub(super) use memory_refusal::assert_original_memory_refusal;

mod native_http_call;
pub(super) use native_http_call::native_http_call;

mod frozen_native_handler;
pub(super) use frozen_native_handler::FrozenNativeHandler;
mod recorded_transport;
pub(super) use recorded_transport::RecordedTransport;
mod source_fixture;
pub(super) use source_fixture::NativeSourceFixture;

use crate::support::{Harness, attested_native_parts, human, survives};
use precision_api::RawCall;
use precision_clock::{Clock, SystemClock};
use precision_contract::precision::analysis::v1 as wire;
use precision_operations::OperationsConfig;
use std::collections::BTreeMap;
use std::sync::Arc;

pub(super) const SERVICE: &str = "/precision.analysis.v1.NativeAnalysisService";

/// Largest actual JSON response of the namespace listed one claim per page, including every cursor.
pub(super) async fn single_claim_page_cap(
    harness: &Harness,
    who: &precision_attribution::AttributionRecord,
    namespace: &str,
) -> u64 {
    let mut token = String::new();
    let mut cap = 0_u64;
    loop {
        let body = serde_json::json!({
            "namespaceId": namespace,
            "pageSize": 1,
            "pageToken": token,
        })
        .to_string();
        let answer = RawCall::send(
            &harness.transport,
            who,
            &format!("{SERVICE}/ListNativeNamespaceClaimsFromSource"),
            &body,
        )
        .await
        .unwrap();
        cap = cap.max(u64::try_from(answer.len()).unwrap());
        match RawCall::next_page_token(&answer) {
            Some(next) => token = next,
            None => return cap,
        }
    }
}

pub(super) fn client(
    harness: &Harness,
    who: &precision_attribution::AttributionRecord,
) -> wire::NativeAnalysisServiceClient<precision_transport::LocalTransport> {
    wire::NativeAnalysisServiceClient::new(harness.transport.clone(), Harness::config(who))
}

/// Runs the actual recompute route in the selected unary response codec.
pub(super) async fn recomputed(
    harness: &Harness,
    who: &precision_attribution::AttributionRecord,
    json: bool,
) -> wire::RecomputeSelectedAnalysisResponse {
    recomputed_with_offer(harness, who, json, None).await
}

pub(super) async fn recomputed_with_offer(
    harness: &Harness,
    who: &precision_attribution::AttributionRecord,
    json: bool,
    max_response_bytes: Option<u64>,
) -> wire::RecomputeSelectedAnalysisResponse {
    let request = wire::RecomputeSelectedAnalysisRequest {
        max_response_bytes,
        ..Default::default()
    };
    if json {
        let raw = RawCall::send(
            &harness.transport,
            who,
            &format!("{SERVICE}/RecomputeSelectedAnalysisWithResponseBudget"),
            &serde_json::to_string(&request).unwrap(),
        )
        .await
        .unwrap();
        serde_json::from_str(&raw).unwrap()
    } else {
        client(harness, who)
            .recompute_selected_analysis_with_response_budget(request)
            .await
            .unwrap()
            .into_owned()
    }
}

pub(super) fn loaded() -> (Harness, wire::NativeAnalysisParameters) {
    loaded_with_config(OperationsConfig::builder().build())
}

pub(super) fn loaded_with_config(
    config: OperationsConfig,
) -> (Harness, wire::NativeAnalysisParameters) {
    loaded_with_clock(config, Arc::new(SystemClock))
}

/// Loads the native fixture into a project whose time is measured on `clock`.
pub(super) fn loaded_with_clock(
    config: OperationsConfig,
    clock: Arc<dyn Clock>,
) -> (Harness, wire::NativeAnalysisParameters) {
    loaded_with_parts_on(config, attested_native_parts(), clock)
}

/// Loads the same native input with the supplied provider composition and clock.
pub(super) fn loaded_with_parts_on(
    config: OperationsConfig,
    parts: precision_operations::AnalysisParts,
    clock: Arc<dyn Clock>,
) -> (Harness, wire::NativeAnalysisParameters) {
    let harness = Harness::with_parts_on(config, parts, clock);
    let path = harness.directory.root().join("native-api.exe");
    std::fs::write(&path, precision_fixtures::import_thunk_image()).unwrap();
    let input = harness
        .api
        .operations()
        .load_input(&path, &human("native-test", "alice"))
        .unwrap()
        .continue_value()
        .expect("test operation completed")
        .image()
        .identity();
    (
        harness,
        wire::NativeAnalysisParameters {
            input: input.to_string(),
            minimum_string_characters: Some(4),
            ..Default::default()
        },
    )
}

/// The coherent status of the catalog: the summary response, and every page of each listing, read in turn.
#[derive(Debug, PartialEq)]
pub(super) struct StatusView {
    summary: wire::GetNativeAnalysisStatusResponse,
    pub(super) selected: Vec<wire::NativeSelectedAnalysis>,
    pub(super) namespaces: Vec<wire::NativeNamespaceSummary>,
    pub(super) invocations: Vec<wire::NativeInvocationObservation>,
    /// Every claim of every namespace, keyed by the namespace identity it belongs to.
    pub(super) claims:
        BTreeMap<String, Vec<precision_contract::precision::annotation::v1::ClaimRecord>>,
    /// Every owning namespace of every claim, keyed by the claim identity.
    pub(super) owners: BTreeMap<String, Vec<String>>,
}

impl std::ops::Deref for StatusView {
    type Target = wire::GetNativeAnalysisStatusResponse;

    fn deref(&self) -> &Self::Target {
        &self.summary
    }
}

/// Every page of one listing: `read` returns one page and the token that resumes after it, empty at the end.
async fn every_page<T, F, Fut>(mut read: F) -> Vec<T>
where
    F: FnMut(String) -> Fut,
    Fut: std::future::Future<Output = (Vec<T>, String)>,
{
    let mut items = Vec::new();
    let mut token = String::new();
    loop {
        let (page, next) = read(token.clone()).await;
        items.extend(page);
        if next.is_empty() {
            return items;
        }
        token = next;
    }
}

pub(super) async fn status(harness: &Harness) -> StatusView {
    let who = human("native-query", "reader");
    let summary = client(harness, &who)
        .get_native_analysis_status(wire::GetNativeAnalysisStatusRequest::default())
        .await
        .unwrap()
        .into_owned();
    survives(&summary);
    let json = RawCall::send(
        &harness.transport,
        &who,
        &format!("{SERVICE}/GetNativeAnalysisStatus"),
        "{}",
    )
    .await
    .unwrap();
    let json: wire::GetNativeAnalysisStatusResponse = serde_json::from_str(&json).unwrap();
    assert_eq!(summary, json);
    let selected = selections(harness, &who).await;
    let namespaces = namespace_summaries(harness, &who).await;
    let invocations = invocation_observations(harness, &who).await;
    let claims = claims_by_namespace(harness, &who, &namespaces).await;
    let owners = owners_by_claim(harness, &who, &claims).await;
    StatusView {
        summary,
        selected,
        namespaces,
        invocations,
        claims,
        owners,
    }
}

async fn selections(
    harness: &Harness,
    who: &precision_attribution::AttributionRecord,
) -> Vec<wire::NativeSelectedAnalysis> {
    every_page(|token| async move {
        let page = client(harness, who)
            .list_native_selections(wire::ListNativeSelectionsRequest {
                page_size: 1,
                page_token: token,
                ..Default::default()
            })
            .await
            .unwrap()
            .into_owned();
        (page.selections, page.next_page_token)
    })
    .await
}

async fn namespace_summaries(
    harness: &Harness,
    who: &precision_attribution::AttributionRecord,
) -> Vec<wire::NativeNamespaceSummary> {
    every_page(|token| async move {
        let page = client(harness, who)
            .list_native_namespaces_from_source(wire::ListNativeNamespacesRequest {
                page_size: 1,
                page_token: token,
                ..Default::default()
            })
            .await
            .unwrap()
            .into_owned();
        (page.namespaces, page.next_page_token)
    })
    .await
}

async fn invocation_observations(
    harness: &Harness,
    who: &precision_attribution::AttributionRecord,
) -> Vec<wire::NativeInvocationObservation> {
    every_page(|token| async move {
        let page = client(harness, who)
            .list_native_invocations(wire::ListNativeInvocationsRequest {
                page_size: 1,
                page_token: token,
                ..Default::default()
            })
            .await
            .unwrap()
            .into_owned();
        (page.invocations, page.next_page_token)
    })
    .await
}

async fn claims_by_namespace(
    harness: &Harness,
    who: &precision_attribution::AttributionRecord,
    namespaces: &[wire::NativeNamespaceSummary],
) -> BTreeMap<String, Vec<precision_contract::precision::annotation::v1::ClaimRecord>> {
    let mut claims = BTreeMap::new();
    for namespace in namespaces {
        let identity = namespace.namespace_id.clone();
        let rows = every_page(|token| {
            let identity = identity.clone();
            async move {
                let page = client(harness, who)
                    .list_native_namespace_claims_from_source(
                        wire::ListNativeNamespaceClaimsRequest {
                            namespace_id: identity,
                            page_size: 1,
                            page_token: token,
                            ..Default::default()
                        },
                    )
                    .await
                    .unwrap()
                    .into_owned();
                (page.claims, page.next_page_token)
            }
        })
        .await;
        claims.insert(namespace.namespace_id.clone(), rows);
    }
    claims
}

async fn owners_by_claim(
    harness: &Harness,
    who: &precision_attribution::AttributionRecord,
    claims: &BTreeMap<String, Vec<precision_contract::precision::annotation::v1::ClaimRecord>>,
) -> BTreeMap<String, Vec<String>> {
    let mut owners = BTreeMap::new();
    for claim in claims.values().flatten() {
        let identity = claim.id.clone();
        let holders = every_page(|token| {
            let identity = identity.clone();
            async move {
                let page = client(harness, who)
                    .list_native_claim_owners(wire::ListNativeClaimOwnersRequest {
                        claim_id: identity,
                        page_size: 1,
                        page_token: token,
                        ..Default::default()
                    })
                    .await
                    .unwrap()
                    .into_owned();
                (page.namespaces, page.next_page_token)
            }
        })
        .await;
        owners.insert(claim.id.clone(), holders);
    }
    owners
}

#[expect(
    clippy::too_many_lines,
    reason = "one scenario walked step by step, its order being what it checks"
)]
pub(super) fn check_status(source: &crate::support::Status, projected: &StatusView) {
    assert_eq!(
        projected.revision.canonical,
        source.revision.canonical.get()
    );
    assert_eq!(projected.revision.derived, source.revision.derived.get());
    assert_eq!(
        projected.revision.incarnation,
        source.revision.incarnation.to_string()
    );
    assert_eq!(projected.revision.view, source.revision.view.to_string());
    assert_eq!(
        projected.selected_count,
        u64::try_from(source.selected.len()).unwrap()
    );
    assert_eq!(
        projected.namespace_count,
        u64::try_from(source.catalog.namespaces.len()).unwrap()
    );
    assert_eq!(
        projected.invocation_count,
        u64::try_from(source.invocations.len()).unwrap()
    );
    assert_eq!(projected.namespaces.len(), source.catalog.namespaces.len());
    for ((namespace, held), record) in source.catalog.namespaces.iter().zip(&projected.namespaces) {
        assert_eq!(record.namespace_id, namespace.identity().to_string());
        let Some(wire::native_namespace_summary::Availability::Available(production)) =
            &record.availability
        else {
            panic!("produced source unavailable")
        };
        assert_eq!(
            production.recipe.request.input,
            held.recipe().request.input.to_string()
        );
        assert_eq!(
            production.recipe.request.producer.name,
            held.recipe().request.producer.name().as_str()
        );
        assert_eq!(
            production.recipe.request.producer.version,
            held.recipe().request.producer.version().as_str()
        );
        assert_eq!(
            production.recipe.load_origin.artifact,
            held.recipe().load_origin.artifact.as_str()
        );
        assert_eq!(
            production.recipe.decoder.configuration,
            held.recipe().decoder.configuration.identity().to_string()
        );
        assert_eq!(production.recipe.artifact, held.recipe().artifact.as_str());
        let full = held.to_full(*namespace).unwrap();
        check_resources(&full, source.attestations.get(namespace), production);
        assert_eq!(
            production.claim_rows,
            u64::try_from(full.claims.len()).unwrap()
        );
        assert_eq!(
            production.read_rows,
            u64::try_from(full.reads.observations().len()).unwrap()
        );
        assert_eq!(
            production.read_revision.is_set(),
            held.read_revision().is_some()
        );
        assert_eq!(
            production.qualification_mapping.is_some(),
            held.qualification().is_some()
        );
        let references = held
            .qualification()
            .map_or(0, |qualification| qualification.references().len());
        assert_eq!(
            production.reference_rows,
            u64::try_from(references).unwrap()
        );
        assert_eq!(
            projected.claims[&record.namespace_id].len(),
            full.claims.len(),
            "every claim row of the namespace appears on a claim page"
        );
    }
    assert_eq!(projected.owners.len(), source.owners.len());
    for (claim, namespaces) in &source.owners {
        assert_eq!(
            projected.owners[&claim.to_string()],
            namespaces
                .iter()
                .map(|namespace| namespace.identity().to_string())
                .collect::<Vec<_>>()
        );
    }
    assert_eq!(projected.invocations.len(), source.invocations.len());
    for (observation, record) in source.invocations.iter().zip(&projected.invocations) {
        assert_eq!(
            record.namespace_id,
            observation.namespace.identity().to_string()
        );
        assert_eq!(
            record.revision.canonical,
            observation.revision.canonical.get()
        );
        assert_eq!(record.revision.derived, observation.revision.derived.get());
        assert_eq!(
            record.revision.incarnation,
            observation.revision.incarnation.to_string()
        );
        assert_eq!(record.revision.view, observation.revision.view.to_string());
    }
}

fn check_resources(
    source: &precision_journal::DerivedNamespace,
    attestation: Option<&precision_resource_bounds::RunAttestation>,
    projected: &wire::NativeNamespaceProduction,
) {
    assert_eq!(
        projected
            .recipe
            .bounds
            .iter()
            .map(|limit| (limit.name.as_str(), limit.unit.as_str(), limit.limit))
            .collect::<Vec<_>>(),
        source
            .recipe
            .bounds
            .iter()
            .map(|(bound, limit)| (bound.name(), bound.unit().name(), limit.value()))
            .collect::<Vec<_>>()
    );
    assert_eq!(
        projected.producing_resources.is_set(),
        attestation.is_some()
    );
    if let Some(attestation) = attestation {
        let retained = &projected.producing_resources;
        assert_eq!(
            retained
                .bounds
                .iter()
                .map(|limit| (limit.name.as_str(), limit.unit.as_str(), limit.limit))
                .collect::<Vec<_>>(),
            attestation
                .iter()
                .map(|(bound, limit)| (bound.name(), bound.unit().name(), limit.value()))
                .collect::<Vec<_>>()
        );
    }
}
