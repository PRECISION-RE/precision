//! Byte cuts and per-item refusals preserve every claim and resume from the last emitted outcome.
use super::support::{loaded, single_claim_page_cap};
use crate::support::human;
use connectrpc::CodecFormat;
use precision_contract::precision::analysis::v1 as wire;

#[tokio::test]
async fn a_claim_page_is_cut_at_the_bound_and_resumes_after_its_last_item() {
    let (harness, parameters) = loaded();
    let who = human("native-fit", "alice");
    let client = wire::NativeAnalysisServiceClient::new(
        harness.transport.clone(),
        crate::support::Harness::config(&who).with_codec_format(CodecFormat::Json),
    );
    let produced = client
        .produce_native_analysis(wire::ProduceNativeAnalysisRequest {
            parameters: parameters.into(),
            ..Default::default()
        })
        .await
        .unwrap()
        .into_owned();
    let namespace = produced.result.namespace_id.clone();
    let complete = client
        .list_native_namespace_claims_from_source(wire::ListNativeNamespaceClaimsRequest {
            namespace_id: namespace.clone(),
            page_size: 1000,
            ..Default::default()
        })
        .await
        .unwrap()
        .into_owned();
    let bound = single_claim_page_cap(&harness, &who, &namespace).await;
    let mut claims = Vec::new();
    let mut pages = 0_usize;
    let mut token = String::new();
    loop {
        let page = client
            .list_native_namespace_claims_from_source(wire::ListNativeNamespaceClaimsRequest {
                namespace_id: namespace.clone(),
                page_size: 1000,
                page_token: token,
                max_page_bytes: Some(bound),
                ..Default::default()
            })
            .await
            .unwrap()
            .into_owned();
        assert!(
            u64::try_from(connectrpc::codec::encode_json(&page).unwrap().len()).unwrap() <= bound
        );
        assert_eq!(page.refusals, []);
        pages += 1;
        claims.extend(page.claims);
        token = page.next_page_token;
        if token.is_empty() {
            break;
        }
    }
    assert!(pages >= 2);
    assert_eq!(claims, complete.claims);
}

#[tokio::test]
async fn an_item_larger_than_the_bound_is_refused_alone_and_the_listing_passes_it() {
    let (harness, parameters) = loaded();
    let who = human("native-fit", "alice");
    let client = wire::NativeAnalysisServiceClient::new(
        harness.transport.clone(),
        crate::support::Harness::config(&who).with_codec_format(CodecFormat::Json),
    );
    let produced = client
        .produce_native_analysis(wire::ProduceNativeAnalysisRequest {
            parameters: parameters.into(),
            ..Default::default()
        })
        .await
        .unwrap()
        .into_owned();
    let namespace = produced.result.namespace_id.clone();
    let complete = client
        .list_native_namespace_claims_from_source(wire::ListNativeNamespaceClaimsRequest {
            namespace_id: namespace.clone(),
            page_size: 1000,
            ..Default::default()
        })
        .await
        .unwrap()
        .into_owned();
    let mut identities = Vec::new();
    let mut refusals = Vec::new();
    let mut token = String::new();
    let bound = 640;
    loop {
        let page = client
            .list_native_namespace_claims_from_source(wire::ListNativeNamespaceClaimsRequest {
                namespace_id: namespace.clone(),
                page_size: 1000,
                page_token: token,
                max_page_bytes: Some(bound),
                ..Default::default()
            })
            .await
            .unwrap()
            .into_owned();
        identities.extend(page.claims.into_iter().map(|claim| claim.id));
        identities.extend(page.refusals.iter().map(|refusal| refusal.item_id.clone()));
        refusals.extend(page.refusals);
        token = page.next_page_token;
        if token.is_empty() {
            break;
        }
    }
    assert_ne!(refusals, []);
    identities.sort();
    let mut expected: Vec<_> = complete.claims.into_iter().map(|claim| claim.id).collect();
    expected.sort();
    assert_eq!(identities, expected);
    assert!(
        refusals
            .iter()
            .all(|refusal| refusal.bound == "api-response-size"
                && refusal.limit == bound
                && refusal.attempted > bound)
    );
}
