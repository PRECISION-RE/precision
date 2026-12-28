//! The paged native listings cover the rows of the catalogue, and a page token from another revision is refused.

use super::support::{client, loaded};
use crate::support::{human, survives};
use connectrpc::ErrorCode;
use precision_contract::precision::analysis::v1 as wire;

#[tokio::test]
async fn namespace_and_claim_pages_cover_every_row_the_summary_reports() {
    let (harness, parameters) = loaded();
    let who = human("native-listing", "alice");
    let produced = client(&harness, &who)
        .produce_native_analysis(wire::ProduceNativeAnalysisRequest {
            parameters: parameters.clone().into(),
            ..Default::default()
        })
        .await
        .unwrap()
        .into_owned();
    let namespaces = client(&harness, &who)
        .list_native_namespaces_from_source(wire::ListNativeNamespacesRequest::default())
        .await
        .unwrap()
        .into_owned();
    survives(&namespaces);
    assert_eq!(namespaces.next_page_token, "");
    let row = namespaces
        .namespaces
        .iter()
        .find(|namespace| namespace.namespace_id == produced.result.namespace_id)
        .expect("the produced namespace is listed");
    let Some(wire::native_namespace_summary::Availability::Available(production)) =
        &row.availability
    else {
        panic!("produced source unavailable")
    };
    assert!(
        production.claim_rows > 0,
        "the fixture must produce claims, or the comparison is vacuous"
    );
    assert!(
        production.bytes > 0 && production.bytes_verified,
        "the byte total of a namespace the pass memory holds is verified exactly: {row:?}"
    );
    let mut claims = Vec::new();
    let mut token = String::new();
    loop {
        let page = client(&harness, &who)
            .list_native_namespace_claims_from_source(wire::ListNativeNamespaceClaimsRequest {
                namespace_id: row.namespace_id.clone(),
                page_size: 1,
                page_token: token.clone(),
                ..Default::default()
            })
            .await
            .unwrap()
            .into_owned();
        survives(&page);
        claims.extend(page.claims);
        if page.next_page_token.is_empty() {
            break;
        }
        token = page.next_page_token;
    }
    assert_eq!(
        claims.len() as u64,
        production.claim_rows,
        "every claim row appears on exactly one page"
    );
}

#[tokio::test]
async fn a_page_token_from_a_revision_the_selection_left_is_refused() {
    let (harness, parameters) = loaded();
    let who = human("native-listing", "alice");
    client(&harness, &who)
        .produce_native_analysis(wire::ProduceNativeAnalysisRequest {
            parameters: parameters.clone().into(),
            ..Default::default()
        })
        .await
        .unwrap();
    let first = client(&harness, &who)
        .list_native_namespaces_from_source(wire::ListNativeNamespacesRequest {
            page_size: 1,
            ..Default::default()
        })
        .await
        .unwrap()
        .into_owned();
    assert!(
        !first.next_page_token.is_empty(),
        "a full page must issue a token, or the stale refusal is not exercised"
    );
    client(&harness, &who)
        .select_native_analysis(wire::SelectNativeAnalysisRequest {
            parameters: parameters.clone().into(),
            expected_revision: first.revision.clone(),
            ..Default::default()
        })
        .await
        .unwrap();
    let error = client(&harness, &who)
        .list_native_namespaces_from_source(wire::ListNativeNamespacesRequest {
            page_size: 1,
            page_token: first.next_page_token,
            ..Default::default()
        })
        .await
        .unwrap_err();
    assert_eq!(
        error.code,
        ErrorCode::Aborted,
        "the token is genuine; the catalogue moved, so the listing is refused as a changed view"
    );
}

#[tokio::test]
async fn an_invalid_page_token_is_refused_as_an_invalid_argument() {
    let (harness, _) = loaded();
    let who = human("native-listing", "alice");
    let error = client(&harness, &who)
        .list_native_namespaces_from_source(wire::ListNativeNamespacesRequest {
            page_token: "not a token".to_owned(),
            ..Default::default()
        })
        .await
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::InvalidArgument);
}

#[tokio::test]
async fn the_invocation_listing_is_empty_before_any_invocation() {
    let (harness, _) = loaded();
    let who = human("native-listing", "alice");
    let page = client(&harness, &who)
        .list_native_invocations(wire::ListNativeInvocationsRequest::default())
        .await
        .unwrap()
        .into_owned();
    assert_eq!(page.invocations.len(), 0);
    assert_eq!(page.next_page_token, "");
}

#[tokio::test]
async fn evidence_pages_of_each_kind_cover_the_counts_of_the_summary() {
    let (harness, parameters) = loaded();
    let who = human("native-listing", "alice");
    let produced = client(&harness, &who)
        .produce_native_analysis(wire::ProduceNativeAnalysisRequest {
            parameters: parameters.clone().into(),
            ..Default::default()
        })
        .await
        .unwrap()
        .into_owned();
    let namespaces = client(&harness, &who)
        .list_native_namespaces_from_source(wire::ListNativeNamespacesRequest::default())
        .await
        .unwrap()
        .into_owned();
    let row = namespaces
        .namespaces
        .iter()
        .find(|namespace| namespace.namespace_id == produced.result.namespace_id)
        .expect("the produced namespace is listed");
    let Some(wire::native_namespace_summary::Availability::Available(production)) =
        &row.availability
    else {
        panic!("produced source unavailable")
    };
    assert!(
        production.read_rows > 0 && production.reference_rows > 0,
        "the fixture must publish reads and references, or the comparison is vacuous"
    );
    let kinds = [
        (
            wire::NativeEvidenceKind::NATIVE_EVIDENCE_KIND_READ,
            production.read_rows,
        ),
        (
            wire::NativeEvidenceKind::NATIVE_EVIDENCE_KIND_REFERENCE,
            production.reference_rows,
        ),
        (
            wire::NativeEvidenceKind::NATIVE_EVIDENCE_KIND_RETURN_READ,
            production.return_read_rows,
        ),
        (
            wire::NativeEvidenceKind::NATIVE_EVIDENCE_KIND_RETURN_QUERY,
            production.return_query_rows,
        ),
        (
            wire::NativeEvidenceKind::NATIVE_EVIDENCE_KIND_REFUSAL,
            production.refusal_rows,
        ),
    ];
    for (kind, expected) in kinds {
        let mut count = 0_u64;
        let mut token = String::new();
        loop {
            let page = client(&harness, &who)
                .list_native_namespace_evidence_from_source(
                    wire::ListNativeNamespaceEvidenceRequest {
                        namespace_id: row.namespace_id.clone(),
                        kind: kind.into(),
                        page_size: 1,
                        page_token: token.clone(),
                        ..Default::default()
                    },
                )
                .await
                .unwrap()
                .into_owned();
            count += u64::try_from(page.rows.len()).unwrap();
            if page.next_page_token.is_empty() {
                break;
            }
            token = page.next_page_token;
        }
        assert_eq!(count, expected, "every row of the kind appears on one page");
    }
}
