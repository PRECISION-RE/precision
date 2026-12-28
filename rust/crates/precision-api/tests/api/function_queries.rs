//! Listing and searching the functions of an input through the generated Connect services.

use connectrpc::{ConnectError, ErrorCode};
use precision_contract::precision::analysis::v1::{AnalyzeStaticRequest, LoadInputRequest};
use precision_contract::precision::annotation::v1::RenameFunctionRequest;
use precision_contract::precision::location::v1::{ImageStage, StagedAddress};
use precision_contract::precision::query::v1::{
    Function, FunctionNameRole, ListFunctionsRequest, ListFunctionsResponse,
    list_functions_request::NameFilter,
};
use precision_fixtures::{SMALL_IMAGE_TEXT_ADDRESS, import_thunk_image};
use precision_operations::OperationsConfig;
use precision_resource_bounds::{ResourceBound, ResourceBounds};

use crate::support::queries::{queried, query_client, runtime};
use crate::support::{Harness, attested_native_parts, code_reference, human};

/// The function the image starts in and the two thunks it reaches.
const START: u64 = SMALL_IMAGE_TEXT_ADDRESS;
const OUTER_THUNK: u64 = SMALL_IMAGE_TEXT_ADDRESS + 16;
const INNER_THUNK: u64 = SMALL_IMAGE_TEXT_ADDRESS + 24;

async fn prepared(bounds: ResourceBounds) -> (Harness, String) {
    let harness = Harness::with_parts(
        OperationsConfig::builder().bounds(bounds).build(),
        attested_native_parts(),
    );
    let who = human("cli", "alice");
    let path = harness.directory.root().join("thunks.exe");
    std::fs::write(&path, import_thunk_image()).unwrap();
    let input = harness
        .analysis(&who)
        .load_input(LoadInputRequest {
            path: path.to_str().unwrap().to_owned(),
            ..Default::default()
        })
        .await
        .unwrap()
        .into_owned()
        .input;
    harness
        .analysis(&who)
        .analyze_static(AnalyzeStaticRequest {
            input: input.clone(),
            ..Default::default()
        })
        .await
        .unwrap();
    (harness, input)
}

fn all(input: &str) -> ListFunctionsRequest {
    ListFunctionsRequest {
        input: input.to_owned(),
        ..Default::default()
    }
}

fn named(input: &str, filter: NameFilter) -> ListFunctionsRequest {
    ListFunctionsRequest {
        name_filter: Some(filter),
        ..all(input)
    }
}

async fn list(
    harness: &Harness,
    request: ListFunctionsRequest,
) -> Result<ListFunctionsResponse, ConnectError> {
    query_client(harness)
        .list_functions(request)
        .await
        .map(connectrpc::client::UnaryResponse::into_owned)
}

async fn entries(harness: &Harness, request: ListFunctionsRequest) -> Vec<u64> {
    list(harness, request)
        .await
        .unwrap()
        .functions
        .iter()
        .map(|function| function.entry)
        .collect()
}

#[tokio::test]
async fn every_candidate_is_listed_with_the_import_a_thunk_reaches() {
    let (harness, input) = prepared(ResourceBounds::default()).await;

    let functions: Vec<Function> = list(&harness, all(&input)).await.unwrap().functions;

    let listed: Vec<_> = functions
        .iter()
        .map(|function| (function.entry, function.import.as_deref()))
        .collect();
    assert_eq!(
        listed,
        [
            (START, None),
            (OUTER_THUNK, Some("KERNEL32.dll!ExitProcess")),
            (INNER_THUNK, Some("KERNEL32.dll!ExitProcess")),
        ]
    );
    for function in &functions {
        assert_eq!(function.names.len(), 0);
        assert_ne!(function.seed_origins.len(), 0);
        assert!(function.block_count.is_some_and(|blocks| blocks > 0));
        assert_eq!(function.returns.len(), 0);
    }
}

#[tokio::test]
async fn an_import_is_found_by_literal_and_by_expression() {
    let (harness, input) = prepared(ResourceBounds::default()).await;
    let thunks = [OUTER_THUNK, INNER_THUNK];

    let literal = named(&input, NameFilter::Literal("ExitProcess".to_owned()));
    assert_eq!(entries(&harness, literal).await, thunks);
    let pattern = named(
        &input,
        NameFilter::Pattern("(?i)kernel32.*exitprocess$".to_owned()),
    );
    assert_eq!(entries(&harness, pattern).await, thunks);
    let folded = named(&input, NameFilter::Literal("exitprocess".to_owned()));
    assert_eq!(entries(&harness, folded).await.len(), 0);
}

#[tokio::test]
async fn a_renamed_function_is_found_by_its_new_name_with_its_claim() {
    let (harness, input) = prepared(ResourceBounds::default()).await;
    let claim = harness
        .annotation(&human("cli", "alice"))
        .rename_function(RenameFunctionRequest {
            element: code_reference(&input).into(),
            new_name: "start_routine".to_owned(),
            ..Default::default()
        })
        .await
        .unwrap()
        .into_owned()
        .receipt
        .claim_id
        .clone();

    let found = list(
        &harness,
        named(&input, NameFilter::Literal("start_".to_owned())),
    )
    .await
    .unwrap();

    assert_eq!(found.functions.len(), 1);
    assert_eq!(found.functions[0].entry, START);
    let name = &found.functions[0].names[0];
    assert_eq!(name.name, "start_routine");
    assert_eq!(
        name.role.as_known(),
        Some(FunctionNameRole::FUNCTION_NAME_ROLE_PRIMARY)
    );
    assert_eq!(
        name.stage.as_known(),
        Some(ImageStage::IMAGE_STAGE_RUNTIME_IMAGE)
    );
    assert_eq!(name.claim_ids, [claim]);
}

#[tokio::test]
async fn a_range_keeps_the_entries_between_its_ends_in_either_stage() {
    let (harness, input) = prepared(ResourceBounds::default()).await;
    let mut request = all(&input);
    request.first = queried(&StagedAddress {
        stage: ImageStage::IMAGE_STAGE_FILE_IMAGE.into(),
        address: precision_fixtures::SMALL_IMAGE_CODE_FILE_OFFSET as u64 + 16,
        ..Default::default()
    })
    .into();
    request.last = queried(&runtime(OUTER_THUNK)).into();

    assert_eq!(entries(&harness, request).await, [OUTER_THUNK]);
}

#[tokio::test]
async fn a_reversed_range_is_refused_and_not_answered_empty() {
    let (harness, input) = prepared(ResourceBounds::default()).await;
    let mut request = all(&input);
    request.first = queried(&runtime(INNER_THUNK)).into();
    request.last = queried(&runtime(OUTER_THUNK)).into();

    let refusal = list(&harness, request).await.unwrap_err();

    assert_eq!(refusal.code, ErrorCode::InvalidArgument);
    let message = refusal.message.unwrap();
    assert!(message.contains("the range is reversed"), "{message}");
}

#[tokio::test]
async fn the_page_bound_cuts_every_page_and_the_pages_cover_the_listing() {
    let mut bounds = ResourceBounds::default();
    bounds.set_limit(ResourceBound::PageEntries, 1);
    let (harness, input) = prepared(bounds).await;
    let mut request = all(&input);
    request.page_size = 100;
    let mut listed = Vec::new();
    loop {
        let response = list(&harness, request.clone()).await.unwrap();
        assert!(response.functions.len() <= 1);
        listed.extend(response.functions.iter().map(|function| function.entry));
        if response.next_page_token.is_empty() {
            break;
        }
        request.page_token = response.next_page_token;
    }
    assert_eq!(listed, [START, OUTER_THUNK, INNER_THUNK]);
}

#[tokio::test]
async fn a_text_that_is_no_expression_and_one_beyond_its_bound_are_refused_apart() {
    let mut bounds = ResourceBounds::default();
    bounds.set_limit(ResourceBound::QueryPatternSize, 1024);
    let (harness, input) = prepared(bounds).await;

    let malformed = named(&input, NameFilter::Pattern("(".to_owned()));
    let refusal = list(&harness, malformed).await.unwrap_err();
    assert_eq!(refusal.code, ErrorCode::InvalidArgument);
    let oversized = named(&input, NameFilter::Pattern("\\w{64}".to_owned()));
    let refusal = list(&harness, oversized).await.unwrap_err();
    assert_eq!(refusal.code, ErrorCode::ResourceExhausted);
    let message = refusal.message.unwrap();
    assert!(message.contains("query-pattern-size of 1024"), "{message}");
}
