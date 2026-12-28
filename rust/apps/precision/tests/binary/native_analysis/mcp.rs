use precision_contract::precision::analysis::v1 as wire;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use super::support::{
    PRODUCED_MINIMUM_STRING_CHARACTERS, SELECTED_MINIMUM_STRING_CHARACTERS, assert_publication,
    assert_recomputed,
};
use crate::support::{BinaryProject, DaemonProcess, McpSession, supplied_executable, unmarked};

async fn call<T: DeserializeOwned>(
    session: &McpSession,
    name: &'static str,
    arguments: Value,
) -> T {
    let response = session.call(name, arguments).await;
    assert_eq!(response.is_error, Some(false), "{response:?}");
    let content = unmarked(response.structured_content.unwrap());
    serde_json::from_value(content).unwrap_or_else(|cause| panic!("{name} response: {cause}"))
}

async fn status(session: &McpSession) -> super::support::StatusView {
    super::support::StatusView {
        summary: call(session, "analysis-status", json!({})).await,
        selected: call::<wire::ListNativeSelectionsResponse>(
            session,
            "list-native-selections",
            json!({}),
        )
        .await
        .selections,
        namespaces: call::<wire::ListNativeNamespacesResponse>(
            session,
            "list-native-namespaces",
            json!({}),
        )
        .await
        .namespaces,
        invocations: call::<wire::ListNativeInvocationsResponse>(
            session,
            "list-native-invocations",
            json!({}),
        )
        .await
        .invocations,
    }
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "requires an independently produced native workspace bundle"]
async fn production_mcp_native_lifecycle_enforces_human_selection_and_routes_through_daemon() {
    let executable = supplied_executable("PACKAGED_PRECISION_EXE");
    for mode in ["direct", "client"] {
        let project = BinaryProject::with_executable(&executable);
        let input = project.load_image(
            "import-thunks.exe",
            &precision_fixtures::import_thunk_image(),
        );
        let daemon = (mode == "client").then(|| DaemonProcess::start(&project, &[]));
        let session = McpSession::start(&project, &["--mode", mode]).await;
        let parameters =
            json!({"input":input,"minimumStringCharacters":PRODUCED_MINIMUM_STRING_CHARACTERS});
        let produced: wire::ProduceNativeAnalysisResponse = call(
            &session,
            "produce-native-analysis",
            json!({"parameters":parameters}),
        )
        .await;
        assert_publication(&produced.result, &input);
        for (source, expected) in [
            (
                "NATIVE_NAMESPACE_SOURCE_OBSERVED",
                wire::NativeNamespaceSource::Observed,
            ),
            (
                "NATIVE_NAMESPACE_SOURCE_CONFIRMED",
                wire::NativeNamespaceSource::Confirmed,
            ),
        ] {
            let summaries: wire::ListNativeNamespacesResponse = call(
                &session,
                "list-native-namespaces",
                json!({"source": source}),
            )
            .await;
            assert_eq!(summaries.source.as_known(), Some(expected));
            let row = summaries
                .namespaces
                .iter()
                .find(|row| row.namespace_id == produced.result.namespace_id)
                .unwrap();
            assert!(matches!(
                &row.availability,
                Some(wire::native_namespace_summary::Availability::Available(_))
            ));
            let page: wire::ListNativeNamespaceClaimsResponse = call(
                &session,
                "list-native-namespace-claims",
                json!({
                    "namespaceId": produced.result.namespace_id, "source": source,
                }),
            )
            .await;
            assert_eq!(page.source.as_known(), Some(expected));
            assert_eq!(
                page.availability.as_known(),
                Some(wire::NativeSourceAvailability::Available)
            );
            assert_ne!(page.claims.len(), 0);
        }
        let before = status(&session).await;
        assert_eq!(before.selected, []);
        let refused = session
            .call(
                "select-native-analysis",
                json!({"parameters":parameters,"expectedRevision":before.revision}),
            )
            .await;
        assert_eq!(refused.is_error, Some(true), "{refused:?}");
        assert_eq!(status(&session).await, before);
        session.finish().await;
        let human = McpSession::start(
            &project,
            &[
                "--mode",
                mode,
                "--decision-origin",
                "human",
                "--client",
                "native-surfaces",
                "--author",
                "alice",
            ],
        )
        .await;
        let selected_parameters =
            json!({"input":input,"minimumStringCharacters":SELECTED_MINIMUM_STRING_CHARACTERS});
        lifecycle(&human, &selected_parameters, &input).await;
        human.finish().await;
        if let Some(daemon) = daemon {
            daemon.kill();
        }
    }
}

async fn lifecycle(session: &McpSession, parameters: &Value, input: &str) {
    let before = status(session).await;
    let selection = json!({"parameters":parameters,"expectedRevision":before.revision});
    let receipt: wire::SelectNativeAnalysisResponse =
        call(session, "select-native-analysis", selection.clone()).await;
    assert!(receipt.receipt.is_set());
    let selected = status(session).await;
    assert_eq!(selected.selected.len(), 1);
    let recorded = serde_json::to_value(&selected.selected[0].selected_by).unwrap();
    assert_eq!(recorded["complete"]["client"], "native-surfaces");
    assert_eq!(recorded["complete"]["author"], "alice");
    let refused = session.call("select-native-analysis", selection).await;
    assert_eq!(refused.is_error, Some(true), "{refused:?}");
    assert_eq!(status(session).await, selected);
    let recomputed: wire::RecomputeSelectedAnalysisResponse =
        call(session, "recompute-selected-analysis", json!({})).await;
    assert_recomputed(&recomputed, input, &selected.selected[0].namespace_id);
    let current = status(session).await;
    assert_eq!(current.selected, selected.selected);
    assert_eq!(current.namespaces.len(), 2);
    let idle: wire::RecomputeSelectedAnalysisResponse =
        call(session, "recompute-selected-analysis", json!({})).await;
    assert_eq!(idle.results, []);
    assert!(!idle.stop.is_set());
    let receipt: wire::DeselectNativeAnalysisResponse = call(session, "deselect-native-analysis", json!({"namespaceId":selected.selected[0].namespace_id,"expectedRevision":current.revision})).await;
    assert!(receipt.receipt.is_set());
    assert_eq!(status(session).await.selected, []);
}
