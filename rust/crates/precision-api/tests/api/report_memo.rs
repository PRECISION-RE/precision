//! The decoded reports the daemon keeps for its queries.

use std::sync::Arc;

use precision_binary_model::InputIdentity;
use precision_contract::precision::analysis::v1::{
    AnalyzeStaticRequest, AnalyzeStaticResponse, AnalyzeStaticView,
};
use precision_contract::precision::annotation::v1::ReturnBehavior;
use precision_journal::constants::CACHE_STAMPS_TABLE;
use precision_operations::constants::IN_FLIGHT_FILE_NAME;
use precision_operations::{OperationsConfig, QueryView, ReportLookup, ReportParameters};
use precision_resource_bounds::{ResourceBound, ResourceBounds};
use precision_store::{Store, StoreRead, StoreWriter};
use precision_store_redb::RedbStore;

use crate::support::queries::{Analysed, file, no_return};
use crate::support::query_images::{CALLEE, reference_image};
use crate::support::{Harness, attested_native_parts};

fn view(analysed: &Analysed, minimum_string_characters: u32) -> Option<QueryView> {
    let input: InputIdentity = analysed.input.parse().unwrap();
    let parameters = ReportParameters::builder()
        .input(input)
        .additional_entries(&[])
        .minimum_string_characters(minimum_string_characters)
        .build();
    analysed
        .harness
        .api
        .operations()
        .query_view(parameters)
        .ok()?
        .continue_value()
}

#[tokio::test]
async fn two_analyses_of_one_input_used_in_turn_are_each_decoded_once() {
    let analysed = Analysed::new(&reference_image()).await;
    analysed.analyse(Some(5)).await;

    let first = view(&analysed, 4).unwrap();
    let other = view(&analysed, 5).unwrap();
    let again = view(&analysed, 4).unwrap();

    assert!(!Arc::ptr_eq(first.report(), other.report()));
    assert!(Arc::ptr_eq(first.report(), again.report()));
}

/// The bounds of the queries are no part of what an analysis is: a report stored under others still answers.
#[tokio::test]
async fn a_changed_query_bound_leaves_the_stored_report_answering() {
    let Analysed { harness, input } = Analysed::new(&reference_image()).await;
    let mut bounds = ResourceBounds::default();
    for bound in [
        ResourceBound::PageEntries,
        ResourceBound::QueryPatternSize,
        ResourceBound::QueryPatternCache,
        ResourceBound::QueryReports,
        ResourceBound::QueryReportMemory,
    ] {
        bounds.set_limit(bound, bounds.limit(bound) / 2);
    }
    let config = OperationsConfig::builder().bounds(bounds).build();
    let reopened = Analysed {
        harness: harness.reopened_with_parts(config, attested_native_parts()),
        input,
    };

    assert!(view(&reopened, 4).is_some());
}

#[tokio::test]
async fn a_report_that_no_longer_answers_is_not_kept() {
    let analysed = Analysed::new(&reference_image()).await;
    let held = view(&analysed, 4).unwrap();
    analysed
        .decide(
            file(CALLEE),
            no_return(ReturnBehavior::RETURN_BEHAVIOR_DOES_NOT_RETURN),
        )
        .await;

    assert!(view(&analysed, 4).is_none());

    assert_eq!(Arc::strong_count(held.report()), 1);
}

#[tokio::test]
async fn a_summary_cannot_cite_the_report_of_a_later_revision() {
    let analysed = Analysed::new(&reference_image()).await;
    let operations = analysed.harness.api.operations();
    let input = analysed.input.parse().unwrap();
    let parameters = ReportParameters::builder()
        .input(input)
        .additional_entries(&[])
        .minimum_string_characters(4)
        .build();
    let original = operations
        .analyze_static_cached(input, &[], 4)
        .unwrap()
        .continue_value()
        .unwrap();
    let held = view(&analysed, 4).unwrap();

    // Change a fact the analysis consumed between producing the summary and asking for its citation.
    analysed
        .decide(
            file(CALLEE),
            no_return(ReturnBehavior::RETURN_BEHAVIOR_DOES_NOT_RETURN),
        )
        .await;
    analysed.analyse(Some(4)).await;
    let replacement = view(&analysed, 4).unwrap();
    assert_ne!(
        held.report().stored().identity.content(),
        replacement.report().stored().identity.content()
    );

    let citation = operations
        .stored_report_of(parameters, original)
        .unwrap()
        .continue_value()
        .unwrap();
    assert!(matches!(citation, ReportLookup::Missing));
    assert!(Arc::ptr_eq(
        replacement.report(),
        view(&analysed, 4).unwrap().report()
    ));
}

#[tokio::test]
async fn writing_the_same_bytes_again_refreshes_the_stamp_without_decoding_again() {
    let analysed = Analysed::new(&reference_image()).await;
    let original = view(&analysed, 4).unwrap();
    let stored = original.report().stored();
    let key = stored.identity.key();
    let bytes = precision_project_format::encode_record(stored.report.as_ref()).unwrap();
    let journal = analysed.harness.api.operations().project().journal();

    // Change the write order, then restore the same bytes while a previous query still holds them.
    for payload in [&b"[]"[..], bytes.as_slice()] {
        assert!(journal.cache_result(key, payload).unwrap().is_continue());
    }

    let refreshed = view(&analysed, 4).unwrap();
    let current = refreshed.report().stored();
    assert!(stored.identity.written() < current.identity.written());
    assert!(Arc::ptr_eq(&stored.report, &current.report));
    let again = view(&analysed, 4).unwrap();
    assert!(Arc::ptr_eq(refreshed.report(), again.report()));
}

/// A report with the right stamp but an invalid record fails the same way on both public paths.
#[tokio::test]
async fn a_damaged_report_names_only_its_publication_and_bytes_and_can_be_rebuilt() {
    use crate::support::human;
    use precision_api::RawCall;

    let analysed = Analysed::new(&reference_image()).await;
    let original = view(&analysed, 4).unwrap();
    let key = original.report().stored().identity.key();
    let journal = analysed.harness.api.operations().project().journal();
    let before = journal.last_sequence().unwrap();
    let poisoned = br#"{"do-not-quote-this-key":"private"}"#;
    let content = InputIdentity::of_content(poisoned);
    assert!(journal.cache_result(key, poisoned).unwrap().is_continue());
    let mut publication = None;
    for method in [
        "/precision.query.v1.QueryService/ListFunctions",
        "/precision.analysis.v1.AnalysisService/AnalyzeStatic",
    ] {
        let failure = RawCall::send(
            &analysed.harness.transport,
            &human("cli", "alice"),
            method,
            &serde_json::json!({"input": analysed.input}).to_string(),
        )
        .await
        .unwrap_err();
        assert_eq!(failure.code(), "failed_precondition", "{failure:?}");
        let message = failure.message().unwrap();
        let identifier = message
            .strip_prefix("stored report ")
            .unwrap()
            .split_whitespace()
            .next()
            .unwrap();
        let id = identifier.parse::<InputIdentity>().unwrap();
        assert_eq!(
            message,
            format!("stored report {id} cannot be decoded from content {content}")
        );
        assert_eq!(*publication.get_or_insert(id), id);
        let remedy = failure.remedy().unwrap();
        assert!(remedy.contains("discard-report --publication <report> --content <content>"));
        assert!(remedy.contains("analyze-static --view summary"));
        assert!(!remedy.contains("do-not-quote-this-key"));
        assert_eq!(
            journal
                .cached_result(key)
                .unwrap()
                .continue_value()
                .unwrap()
                .unwrap(),
            poisoned
        );
        assert_eq!(journal.last_sequence().unwrap(), before);
    }
    assert_eq!(
        journal
            .discard_cached_result(publication.unwrap(), content)
            .unwrap()
            .continue_value(),
        Some(true)
    );
    assert!(view(&analysed, 4).is_none());
    analysed.analyse(None).await;
    let rebuilt = view(&analysed, 4).unwrap();
    assert_eq!(
        rebuilt.report().stored().identity.content(),
        original.report().stored().identity.content()
    );
    assert_eq!(journal.last_sequence().unwrap(), before);
}

/// Replaces the one stored stamp with bytes that no longer decode, while the project is closed.
fn damage_the_stamp(analysed: Analysed) -> Analysed {
    let Analysed { harness, input } = analysed;
    let directory = harness.into_directory();
    let store = RedbStore::open(&directory.root().join(".precision").join("state.redb")).unwrap();
    let mut writer = store.write().unwrap();
    let row = writer
        .last(CACHE_STAMPS_TABLE)
        .unwrap()
        .expect("a published report");
    writer
        .put(
            CACHE_STAMPS_TABLE,
            row.key(),
            br#"{"do-not-leak":"secret"}"#,
        )
        .unwrap();
    writer.commit().unwrap();
    drop(store);
    Analysed {
        harness: Harness::open_directory(
            directory,
            OperationsConfig::builder().build(),
            attested_native_parts(),
        ),
        input,
    }
}

/// A damaged stamp refuses its own report by name and leaves every other report alone.
#[tokio::test]
async fn a_damaged_stamp_refuses_its_report_by_name_and_blocks_no_other() {
    use crate::support::human;
    use precision_api::RawCall;

    let analysed = damage_the_stamp(Analysed::new(&reference_image()).await);
    // Another report of the project is published beside the damaged row.
    analysed.analyse(Some(5)).await;
    assert!(view(&analysed, 5).is_some());

    let mut named = None;
    for method in [
        "/precision.query.v1.QueryService/ListFunctions",
        "/precision.analysis.v1.AnalysisService/AnalyzeStatic",
    ] {
        let failure = RawCall::send(
            &analysed.harness.transport,
            &human("cli", "alice"),
            method,
            &serde_json::json!({"input": analysed.input}).to_string(),
        )
        .await
        .unwrap_err();
        assert_eq!(failure.code(), "failed_precondition", "{failure:?}");
        let message = failure.message().unwrap();
        assert!(!message.contains("do-not-leak"), "{message}");
        let (report, content) = message
            .strip_prefix("stored report ")
            .and_then(|rest| rest.split_once(" has a damaged stamp beside content "))
            .expect("the refusal names the report");
        let identities = (
            report.parse::<InputIdentity>().unwrap(),
            content.parse::<InputIdentity>().unwrap(),
        );
        assert_eq!(*named.get_or_insert(identities), identities);
        let remedy = failure.remedy().unwrap();
        assert!(remedy.contains("discard-report --publication <report> --content <content>"));
    }

    let (report, content) = named.unwrap();
    let journal = analysed.harness.api.operations().project().journal();
    assert_eq!(
        journal
            .discard_cached_result(report, content)
            .unwrap()
            .continue_value(),
        Some(true)
    );
    assert!(view(&analysed, 4).is_none());
    assert!(view(&analysed, 5).is_some());
    analysed.analyse(None).await;
    assert!(view(&analysed, 4).is_some());
}

/// The citation is optional: a lookup that is refused does not take the finished analysis with it.
#[tokio::test]
async fn a_summary_whose_citation_cannot_be_looked_up_answers_the_analysis() {
    use crate::support::human;

    async fn summarise(harness: &Harness, input: &str) -> AnalyzeStaticResponse {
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

    let Analysed { harness, input } = Analysed::new(&reference_image()).await;
    let whole = summarise(&harness, &input).await;
    let whole = whole.summary.as_option().unwrap();
    assert!(whole.stored_report.as_option().is_some());

    // A process that died while it read a stored report leaves that pass disabled at the next start.
    let directory = harness.into_directory();
    std::fs::write(
        directory
            .root()
            .join(".precision")
            .join(IN_FLIGHT_FILE_NAME),
        r#"[{"origin":"built-in","name":"stored-report-read"}]"#,
    )
    .unwrap();
    let harness = Harness::open_directory(
        directory,
        OperationsConfig::builder().build(),
        attested_native_parts(),
    );

    let answered = summarise(&harness, &input).await;
    let answered = answered.summary.as_option().unwrap();

    assert!(answered.stored_report.as_option().is_none());
    assert_eq!(answered.function_count, whole.function_count);
}
