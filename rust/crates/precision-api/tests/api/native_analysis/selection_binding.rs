//! A selection continuation is bound to the digest of the complete selected set, not to a namespace cursor.

use super::support::{client, loaded, status};
use crate::support::human;
use connectrpc::ErrorCode;
use precision_contract::precision::analysis::v1 as wire;
use precision_fixtures::SMALL_IMAGE_TEXT_ADDRESS;

/// Selects `parameters` for `who` at the current revision, as the selection surface does.
async fn select(
    harness: &crate::support::Harness,
    who: &precision_attribution::AttributionRecord,
    parameters: &wire::NativeAnalysisParameters,
) {
    let before = status(harness).await;
    client(harness, who)
        .select_native_analysis(wire::SelectNativeAnalysisRequest {
            parameters: parameters.clone().into(),
            expected_revision: before.revision.clone(),
            ..Default::default()
        })
        .await
        .unwrap();
}

#[tokio::test]
async fn a_continuation_is_accepted_while_the_selected_set_is_unchanged() {
    let (harness, parameters) = loaded();
    let who = human("native-selection-binding", "alice");
    select(&harness, &who, &parameters).await;
    let mut other = parameters.clone();
    other.entry_points = vec![SMALL_IMAGE_TEXT_ADDRESS];
    select(&harness, &who, &other).await;
    let first = client(&harness, &who)
        .list_native_selections(wire::ListNativeSelectionsRequest {
            page_size: 1,
            ..Default::default()
        })
        .await
        .unwrap()
        .into_owned();
    assert_eq!(first.selections.len(), 1);
    assert!(
        !first.next_page_token.is_empty(),
        "two selections page into two pages"
    );
    let second = client(&harness, &who)
        .list_native_selections(wire::ListNativeSelectionsRequest {
            page_size: 1,
            page_token: first.next_page_token,
            ..Default::default()
        })
        .await
        .unwrap()
        .into_owned();
    assert_eq!(second.selections.len(), 1);
    let last = client(&harness, &who)
        .list_native_selections(wire::ListNativeSelectionsRequest {
            page_size: 1,
            page_token: second.next_page_token,
            ..Default::default()
        })
        .await
        .unwrap()
        .into_owned();
    assert_eq!(last.selections.len(), 0);
    assert_eq!(last.next_page_token, "");
}

#[tokio::test]
async fn unrelated_derived_activity_does_not_stale_a_continuation() {
    let (harness, parameters) = loaded();
    let who = human("native-selection-binding", "alice");
    select(&harness, &who, &parameters).await;
    let mut other = parameters.clone();
    other.entry_points = vec![SMALL_IMAGE_TEXT_ADDRESS];
    select(&harness, &who, &other).await;
    let first = client(&harness, &who)
        .list_native_selections(wire::ListNativeSelectionsRequest {
            page_size: 1,
            ..Default::default()
        })
        .await
        .unwrap()
        .into_owned();
    client(&harness, &who)
        .produce_native_analysis(wire::ProduceNativeAnalysisRequest {
            parameters: parameters.clone().into(),
            ..Default::default()
        })
        .await
        .unwrap();
    let second = client(&harness, &who)
        .list_native_selections(wire::ListNativeSelectionsRequest {
            page_size: 1,
            page_token: first.next_page_token,
            ..Default::default()
        })
        .await
        .unwrap()
        .into_owned();
    assert_eq!(second.selections.len(), 1);
}

#[tokio::test]
async fn a_changed_selected_set_refuses_the_continuation_as_aborted() {
    let (harness, parameters) = loaded();
    let who = human("native-selection-binding", "alice");
    select(&harness, &who, &parameters).await;
    let mut other = parameters.clone();
    other.entry_points = vec![SMALL_IMAGE_TEXT_ADDRESS];
    select(&harness, &who, &other).await;
    let first = client(&harness, &who)
        .list_native_selections(wire::ListNativeSelectionsRequest {
            page_size: 1,
            ..Default::default()
        })
        .await
        .unwrap()
        .into_owned();
    let mut third = parameters.clone();
    third.entry_points = vec![SMALL_IMAGE_TEXT_ADDRESS, SMALL_IMAGE_TEXT_ADDRESS];
    select(&harness, &who, &third).await;
    let error = client(&harness, &who)
        .list_native_selections(wire::ListNativeSelectionsRequest {
            page_size: 1,
            page_token: first.next_page_token,
            ..Default::default()
        })
        .await
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::Aborted);
}
