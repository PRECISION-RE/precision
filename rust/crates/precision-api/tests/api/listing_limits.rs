//! A raised page bound admits a page size no listing could reserve rows for.

use std::sync::Arc;

use precision_clock::SystemClock;
use precision_contract::precision::analysis::v1::{
    ListNativeNamespacesRequest, NativeAnalysisParameters, NativeAnalysisServiceClient,
    ProduceNativeAnalysisRequest,
};
use precision_operations::OperationsConfig;
use precision_resource_bounds::{ResourceBound, ResourceBounds};

use crate::support::{Harness, attested_native_parts, human};

/// Minimum string lengths whose analyses publish one namespace each.
const PUBLISHED_MINIMUMS: [u32; 2] = [4, 5];

#[tokio::test]
async fn the_largest_page_size_under_a_raised_bound_gives_a_page() {
    let mut bounds = ResourceBounds::default();
    bounds.set_limit(ResourceBound::PageEntries, u64::MAX);
    let harness = Harness::with_config(OperationsConfig::builder().bounds(bounds).build());
    let client =
        NativeAnalysisServiceClient::new(harness.transport.clone(), Harness::anonymous_config());

    let listed = client
        .list_native_namespaces_from_source(ListNativeNamespacesRequest {
            page_size: i32::MAX,
            ..Default::default()
        })
        .await
        .unwrap()
        .into_owned();

    assert_eq!(listed.namespaces.len(), 0);
    assert_eq!(listed.next_page_token, "");
}

#[tokio::test]
async fn the_largest_page_size_under_a_raised_bound_lists_every_namespace() {
    let mut bounds = ResourceBounds::default();
    bounds.set_limit(ResourceBound::PageEntries, u64::MAX);
    let harness = Harness::with_parts_on(
        OperationsConfig::builder().bounds(bounds).build(),
        attested_native_parts(),
        Arc::new(SystemClock),
    );
    let who = human("native-listing", "alice");
    let path = harness.directory.root().join("listed.exe");
    std::fs::write(&path, precision_fixtures::import_thunk_image()).unwrap();
    let input = harness
        .api
        .operations()
        .load_input(&path, &who)
        .unwrap()
        .continue_value()
        .unwrap()
        .image()
        .identity();
    let client = NativeAnalysisServiceClient::new(harness.transport.clone(), Harness::config(&who));
    let mut published = Vec::new();
    for minimum in PUBLISHED_MINIMUMS {
        let parameters = NativeAnalysisParameters {
            input: input.to_string(),
            minimum_string_characters: Some(minimum),
            ..Default::default()
        };
        let produced = client
            .produce_native_analysis(ProduceNativeAnalysisRequest {
                parameters: parameters.into(),
                ..Default::default()
            })
            .await
            .unwrap()
            .into_owned();
        published.push(produced.result.namespace_id.clone());
    }

    let listed = client
        .list_native_namespaces_from_source(ListNativeNamespacesRequest {
            page_size: i32::MAX,
            ..Default::default()
        })
        .await
        .unwrap()
        .into_owned();

    let mut rows: Vec<_> = listed
        .namespaces
        .iter()
        .map(|namespace| namespace.namespace_id.clone())
        .collect();
    rows.sort();
    published.sort();
    assert_eq!(rows, published);
    assert_eq!(listed.next_page_token, "");
}
