//! Focused queries over the stored report, through the generated Connect services.

use std::sync::Arc;

use connectrpc::ErrorCode;
use precision_binary_model::InputIdentity;
use precision_contract::precision::analysis::v1::{
    AnalyzeStaticRequest, AnalyzeStaticResponse, AnalyzeStaticView, LoadInputRequest,
    StaticReportCitation, StaticStringEncoding, native_report_cache_outcome,
};
use precision_contract::precision::annotation::v1::RenameFunctionRequest;
use precision_contract::precision::query::v1::{
    Coverage, SearchStringsRequest, SearchStringsResponse, search_strings_request::TextFilter,
};
use precision_fixtures::{SMALL_IMAGE_TEXT_ADDRESS, small_image_with_code};
use precision_operations::{OperationsConfig, ReportParameters};

use crate::support::queries::query_client;
use crate::support::{Harness, attested_native_parts, code_of, code_reference, human};

/// Offset in the code section of each string of the image, with its text and its encoding.
///
/// Each ASCII text is short enough that its bytes read as UTF-16 end before the minimum length.
const STRINGS: [(usize, &str, StaticStringEncoding); 4] = [
    (
        0x40,
        "a.cpp",
        StaticStringEncoding::STATIC_STRING_ENCODING_ASCII,
    ),
    (
        0x50,
        "b.cpp",
        StaticStringEncoding::STATIC_STRING_ENCODING_ASCII,
    ),
    (
        0x60,
        "c text",
        StaticStringEncoding::STATIC_STRING_ENCODING_ASCII,
    ),
    (
        0x80,
        "wide.txt",
        StaticStringEncoding::STATIC_STRING_ENCODING_UTF16_LE,
    ),
];

/// Size of the code section of the image, its strings included.
const CODE_BYTES: usize = 0x100;

/// An image whose code pushes the address of each string and returns.
fn image_with_strings() -> Vec<u8> {
    let mut code = vec![0; CODE_BYTES];
    let mut instruction = 0;
    for (offset, text, encoding) in STRINGS {
        let address =
            u32::try_from(SMALL_IMAGE_TEXT_ADDRESS).unwrap() + u32::try_from(offset).unwrap();
        code[instruction] = 0x68;
        code[instruction + 1..instruction + 5].copy_from_slice(&address.to_le_bytes());
        instruction += 5;
        let bytes: Vec<u8> = if encoding == StaticStringEncoding::STATIC_STRING_ENCODING_UTF16_LE {
            text.encode_utf16()
                .chain([0])
                .flat_map(u16::to_le_bytes)
                .collect()
        } else {
            text.bytes().chain([0]).collect()
        };
        code[offset..offset + bytes.len()].copy_from_slice(&bytes);
    }
    code[instruction] = 0xc3;
    small_image_with_code(&code)
}

fn attested_harness() -> Harness {
    Harness::with_parts(OperationsConfig::builder().build(), attested_native_parts())
}

async fn load(harness: &Harness) -> String {
    let path = harness.directory.root().join("strings.exe");
    std::fs::write(&path, image_with_strings()).unwrap();
    harness
        .analysis(&human("cli", "alice"))
        .load_input(LoadInputRequest {
            path: path.to_str().unwrap().to_owned(),
            ..Default::default()
        })
        .await
        .unwrap()
        .into_owned()
        .input
}

async fn summary(harness: &Harness, input: &str) -> AnalyzeStaticResponse {
    harness
        .analysis(&human("cli", "alice"))
        .analyze_static(AnalyzeStaticRequest {
            input: input.to_owned(),
            view: AnalyzeStaticView::ANALYZE_STATIC_VIEW_SUMMARY.into(),
            ..Default::default()
        })
        .await
        .unwrap()
        .into_owned()
}

fn search(input: &str) -> SearchStringsRequest {
    SearchStringsRequest {
        input: input.to_owned(),
        ..Default::default()
    }
}

async fn page(harness: &Harness, request: SearchStringsRequest) -> SearchStringsResponse {
    query_client(harness)
        .search_strings(request)
        .await
        .unwrap()
        .into_owned()
}

#[tokio::test]
async fn a_search_without_a_stored_report_names_the_analysis_that_prepares_it() {
    let harness = attested_harness();
    let input = load(&harness).await;

    let refusal = query_client(&harness)
        .search_strings(search(&input))
        .await
        .err()
        .unwrap();

    assert_eq!(refusal.code, ErrorCode::FailedPrecondition);
    let message = refusal.message.unwrap();
    assert!(message.contains("run analyze-static"), "{message}");
    assert!(message.contains("--view summary"), "{message}");
    let bound = "within derived-cache-size of 268435456 bytes";
    assert!(message.contains(bound), "{message}");
}

#[tokio::test]
async fn a_build_without_attestation_is_refused_for_its_provider_and_not_for_a_missing_report() {
    let harness = Harness::new();
    let input = load(&harness).await;

    let prepared = summary(&harness, &input).await;
    let report = prepared.summary.as_option().unwrap();
    assert!(report.stored_report.as_option().is_none());
    assert!(matches!(
        report.cache.outcome,
        Some(native_report_cache_outcome::Outcome::Uncached(_))
    ));
    let refusal = query_client(&harness)
        .search_strings(search(&input))
        .await
        .err()
        .unwrap();

    assert_eq!(refusal.code, ErrorCode::FailedPrecondition);
    let message = refusal.message.unwrap();
    assert!(message.contains("this build stores no report"), "{message}");
    assert!(message.contains("attestation is refused"), "{message}");
    assert!(!message.contains("no stored report"), "{message}");
}

#[tokio::test]
async fn the_summary_view_counts_and_cites_the_report_without_any_list() {
    let harness = attested_harness();
    let input = load(&harness).await;

    let response = summary(&harness, &input).await;

    assert_eq!(response.functions.len(), 0);
    assert_eq!(response.references.len(), 0);
    assert_eq!(response.data_references.len(), 0);
    assert_eq!(response.strings.len(), 0);
    assert_eq!(response.input, input);
    let report = response.summary.as_option().unwrap();
    assert_eq!(report.function_count, 1);
    assert_eq!(report.string_count, STRINGS.len() as u64);
    assert_eq!(report.data_reference_count, STRINGS.len() as u64);
    assert!(matches!(
        report.cache.outcome,
        Some(native_report_cache_outcome::Outcome::Published(_))
    ));
    let citation = report.stored_report.as_option().unwrap();
    assert_eq!(citation.input, input);
    let again = summary(&harness, &input).await;
    let again = again.summary.as_option().unwrap();
    assert!(matches!(
        again.cache.outcome,
        Some(native_report_cache_outcome::Outcome::Hit(_))
    ));
    assert_eq!(again.stored_report.as_option(), Some(citation));
}

#[tokio::test]
async fn the_pages_together_list_every_string_once_and_cite_one_report() {
    let harness = attested_harness();
    let input = load(&harness).await;
    let prepared = summary(&harness, &input).await;
    let citation: StaticReportCitation = prepared
        .summary
        .as_option()
        .unwrap()
        .stored_report
        .as_option()
        .unwrap()
        .clone();
    let mut request = search(&input);
    request.page_size = 1;
    let mut listed = Vec::new();
    loop {
        let response = page(&harness, request.clone()).await;
        assert_eq!(response.report.as_option(), Some(&citation));
        assert!(response.revision.as_option().is_some());
        let coverage = response.coverage.as_option().unwrap();
        assert_eq!(
            coverage.report_scan.as_known(),
            Some(Coverage::COVERAGE_COMPLETE)
        );
        assert_eq!(
            coverage.image_evidence.as_known(),
            Some(Coverage::COVERAGE_PARTIAL)
        );
        assert_eq!(response.refusals.len(), 0);
        for found in response.strings {
            assert_eq!(found.referencing_instructions, 1);
            listed.push((
                found.address.as_option().unwrap().address,
                found.text,
                found.encoding.as_known().unwrap(),
            ));
        }
        if response.next_page_token.is_empty() {
            break;
        }
        request.page_token = response.next_page_token;
    }
    let expected: Vec<_> = STRINGS
        .iter()
        .map(|&(offset, text, encoding)| {
            (
                SMALL_IMAGE_TEXT_ADDRESS + offset as u64,
                text.to_owned(),
                encoding,
            )
        })
        .collect();
    assert_eq!(listed, expected);
}

#[tokio::test]
async fn a_literal_and_an_encoding_each_narrow_the_strings() {
    let harness = attested_harness();
    let input = load(&harness).await;
    summary(&harness, &input).await;

    let mut request = search(&input);
    request.text_filter = Some(TextFilter::Literal(".cpp".to_owned()));
    let found = page(&harness, request).await;
    let texts: Vec<_> = found
        .strings
        .iter()
        .map(|found| found.text.as_str())
        .collect();
    assert_eq!(texts, ["a.cpp", "b.cpp"]);

    let mut request = search(&input);
    request.encoding = StaticStringEncoding::STATIC_STRING_ENCODING_UTF16_LE.into();
    let found = page(&harness, request).await;
    let texts: Vec<_> = found
        .strings
        .iter()
        .map(|found| found.text.as_str())
        .collect();
    assert_eq!(texts, ["wide.txt"]);

    let mut request = search(&input);
    request.text_filter = Some(TextFilter::Literal("A.CPP".to_owned()));
    assert_eq!(page(&harness, request).await.strings.len(), 0);

    let mut request = search(&input);
    request.text_filter = Some(TextFilter::Pattern("(?i)^A\\.CPP$".to_owned()));
    let found = page(&harness, request).await;
    let texts: Vec<_> = found
        .strings
        .iter()
        .map(|found| found.text.as_str())
        .collect();
    assert_eq!(texts, ["a.cpp"]);
}

#[tokio::test]
async fn a_token_is_refused_under_another_request_and_after_a_rename() {
    let harness = attested_harness();
    let input = load(&harness).await;
    summary(&harness, &input).await;
    let mut request = search(&input);
    request.page_size = 1;
    let first = page(&harness, request.clone()).await;
    request.page_token = first.next_page_token.clone();

    let mut other = request.clone();
    other.text_filter = Some(TextFilter::Literal("a.c".to_owned()));
    let refusal = query_client(&harness)
        .search_strings(other)
        .await
        .err()
        .unwrap();
    assert_eq!(refusal.code, ErrorCode::Aborted);
    let message = refusal.message.unwrap();
    assert!(message.contains("another request"), "{message}");

    harness
        .annotation(&human("cli", "alice"))
        .rename_function(RenameFunctionRequest {
            element: code_reference(&input).into(),
            new_name: "renamed".to_owned(),
            ..Default::default()
        })
        .await
        .unwrap();
    let refusal = query_client(&harness)
        .search_strings(request.clone())
        .await
        .err()
        .unwrap();
    assert_eq!(refusal.code, ErrorCode::Aborted);
    let message = refusal.message.unwrap();
    assert!(message.contains("analysis view changed"), "{message}");

    request.page_token.clear();
    assert_eq!(page(&harness, request).await.report, first.report);
}

#[tokio::test]
async fn a_text_the_server_never_issued_is_not_a_page_token() {
    let harness = attested_harness();
    let input = load(&harness).await;
    let mut request = search(&input);
    request.page_token = "not a token".to_owned();

    let refusal = query_client(&harness).search_strings(request).await;

    assert_eq!(code_of(refusal), ErrorCode::InvalidArgument);
}

#[tokio::test]
async fn every_query_of_the_same_stored_bytes_shares_one_decoded_report() {
    let harness = attested_harness();
    let input = load(&harness).await;
    summary(&harness, &input).await;
    let operations = Arc::clone(harness.api.operations());
    let identity: InputIdentity = input.parse().unwrap();
    let parameters = ReportParameters::builder()
        .input(identity)
        .additional_entries(&[])
        .minimum_string_characters(4)
        .build();
    let view = || {
        operations
            .query_view(parameters)
            .unwrap()
            .continue_value()
            .unwrap()
    };

    let first = view();
    let second = view();

    assert!(Arc::ptr_eq(first.report(), second.report()));
}
