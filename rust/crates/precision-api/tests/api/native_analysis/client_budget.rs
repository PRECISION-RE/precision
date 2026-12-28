//! A paged call carries the client's byte budget, and the server fits each page under the smaller of that budget and
//! its own bound: the budget is the client's, filled by the paged sender when the request states none.

use super::support::{client, loaded, single_claim_page_cap};
use crate::support::human;
use precision_api::RawCall;
use precision_contract::precision::analysis::v1 as wire;
use precision_resource_bounds::ResourceBounds;

const CLAIMS_PATH: &str =
    "/precision.analysis.v1.NativeAnalysisService/ListNativeNamespaceClaimsFromSource";

#[tokio::test]
async fn a_paged_call_fills_the_client_budget_and_every_page_fits_under_it() {
    let (harness, parameters) = loaded();
    let who = human("native-budget", "alice");
    let produced = client(&harness, &who)
        .produce_native_analysis(wire::ProduceNativeAnalysisRequest {
            parameters: parameters.clone().into(),
            ..Default::default()
        })
        .await
        .unwrap()
        .into_owned();
    let complete = client(&harness, &who)
        .list_native_namespace_claims_from_source(wire::ListNativeNamespaceClaimsRequest {
            namespace_id: produced.result.namespace_id.clone(),
            page_size: 1000,
            ..Default::default()
        })
        .await
        .unwrap()
        .into_owned();
    let claim_count = complete.claims.len();
    let budget = single_claim_page_cap(&harness, &who, &produced.result.namespace_id).await;
    let mut pages = 0_usize;
    let mut claims = Vec::new();
    let mut body = format!(
        "{{\"namespaceId\":\"{}\",\"pageSize\":1000}}",
        produced.result.namespace_id
    );
    loop {
        let cap = if pages.is_multiple_of(2) {
            budget
        } else {
            budget * 2
        };
        let client_bounds = ResourceBounds::builder()
            .api_response_size_bytes(cap)
            .build();
        let answer =
            RawCall::send_paged(&harness.transport, &who, CLAIMS_PATH, &body, &client_bounds)
                .await
                .unwrap();
        assert!(
            u64::try_from(answer.len()).unwrap() <= cap,
            "a page never exceeds the client's budget"
        );
        let page: wire::ListNativeNamespaceClaimsResponse = serde_json::from_str(&answer).unwrap();
        assert_eq!(page.refusals, []);
        pages += 1;
        claims.extend(page.claims);
        match RawCall::next_page_token(&answer) {
            Some(token) => {
                let mut next: serde_json::Value = serde_json::from_str(&body).unwrap();
                // Change the offer between pages and use the original protocol spelling.
                next["max_page_bytes"] = serde_json::Value::from(if pages.is_multiple_of(2) {
                    budget.to_string()
                } else {
                    u64::MAX.to_string()
                });
                body = RawCall::with_page_token(&next.to_string(), &token);
            }
            None => break,
        }
    }
    assert!(
        pages >= 2,
        "the client's budget must cut the listing, which the server bound alone would not"
    );
    assert_eq!(
        claims.len(),
        claim_count,
        "every claim appears on exactly one page"
    );
    assert_eq!(
        claims, complete.claims,
        "the page cut must preserve order and identity"
    );
    assert_eq!(
        RawCall::page_token(&RawCall::with_page_token("{}", "token")),
        Some("token".to_owned()),
        "a page token is written into the body and read back"
    );
    assert_eq!(
        RawCall::page_token("{}"),
        None,
        "a first page carries no token"
    );
}
