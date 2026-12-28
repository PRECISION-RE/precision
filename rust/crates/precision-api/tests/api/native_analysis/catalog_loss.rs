use connectrpc::ErrorCode;
use precision_api::RawCall;
use precision_contract::precision::analysis::v1 as wire;
use precision_operations::OperationsConfig;

use super::support::{SERVICE, client, loaded, status};
use crate::support::{Harness, attested_native_parts, discard_catalog, human, survives};

async fn lost_catalog() -> (
    Harness,
    super::support::StatusView,
    wire::NativeAnalysisParameters,
) {
    let (harness, parameters) = loaded();
    let who = human("native-cache-loss", "alice");
    let produced = client(&harness, &who)
        .produce_native_analysis(wire::ProduceNativeAnalysisRequest {
            parameters: parameters.clone().into(),
            ..Default::default()
        })
        .await
        .unwrap()
        .into_owned();
    let before = status(&harness).await;
    client(&harness, &who)
        .select_native_analysis(wire::SelectNativeAnalysisRequest {
            parameters: parameters.clone().into(),
            expected_revision: before.revision.clone(),
            ..Default::default()
        })
        .await
        .unwrap();
    let selected = status(&harness).await;
    assert_eq!(selected.selected.len(), 1);
    assert_eq!(
        selected.selected[0].namespace_id,
        produced.result.namespace_id
    );
    harness.api.operations().checkpoint().unwrap();
    let directory = harness.into_directory();
    discard_catalog(&directory);
    let reopened = Harness::open_directory(
        directory,
        OperationsConfig::builder().build(),
        attested_native_parts(),
    );
    (reopened, selected, parameters)
}

#[tokio::test]
async fn native_selection_and_fresh_execution_survive_complete_catalog_loss_through_both_codecs() {
    for json in [false, true] {
        let (harness, original, parameters) = lost_catalog().await;
        let who = human("native-cache-loss", "alice");
        let fresh = status(&harness).await;
        assert_eq!(fresh.selected, original.selected);
        assert_eq!(fresh.namespaces, []);
        assert_eq!(fresh.invocations, []);
        assert_eq!(fresh.revision.canonical, original.revision.canonical);
        assert_ne!(fresh.revision.incarnation, original.revision.incarnation);
        assert_eq!(
            client(&harness, &who)
                .deselect_native_analysis(wire::DeselectNativeAnalysisRequest {
                    namespace_id: original.selected[0].namespace_id.clone(),
                    expected_revision: original.revision.clone(),
                    ..Default::default()
                })
                .await
                .unwrap_err()
                .code,
            ErrorCode::Aborted
        );
        assert_eq!(status(&harness).await, fresh);
        let response: wire::RecomputeSelectedAnalysisResponse = if json {
            let raw = RawCall::send(
                &harness.transport,
                &who,
                &format!("{SERVICE}/RecomputeSelectedAnalysisWithResponseBudget"),
                "{}",
            )
            .await
            .unwrap();
            serde_json::from_str(&raw).unwrap()
        } else {
            client(&harness, &who)
                .recompute_selected_analysis_with_response_budget(
                    wire::RecomputeSelectedAnalysisRequest::default(),
                )
                .await
                .unwrap()
                .into_owned()
        };
        survives(&response);
        assert!(!response.stop.is_set());
        assert_eq!(response.results.len(), 1);
        let Some(wire::native_recompute_result::Outcome::Published(result)) =
            &response.results[0].outcome
        else {
            panic!("cache loss requires actual native reconstruction")
        };
        assert_eq!(result.namespace_id, original.selected[0].namespace_id);
        assert_eq!(result.report.input, parameters.input);
        assert_eq!(result.read_revision, response.results[0].observed_revision);
        assert_eq!(result.read_revision.incarnation, fresh.revision.incarnation);
        assert_ne!(
            result.read_revision.incarnation,
            original.revision.incarnation
        );
        assert!(matches!(
            result.publication.outcome,
            Some(wire::native_publication_outcome::Outcome::Stored(_))
        ));
        let Some(wire::native_report_cache_outcome::Outcome::Published(cache)) =
            &result.cache.outcome
        else {
            panic!("old-incarnation report data must not be reused")
        };
        assert!(matches!(
            cache.outcome.outcome,
            Some(wire::native_cache_write_outcome::Outcome::Stored(true))
        ));
        let current = status(&harness).await;
        assert_eq!(current.selected, original.selected);
        assert_eq!(current.revision.canonical, original.revision.canonical);
        assert_eq!(current.namespaces.len(), 1);
    }
}
