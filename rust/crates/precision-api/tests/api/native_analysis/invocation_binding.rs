use super::support::loaded;
use crate::support::{Harness, attested_native_parts, human};
use connectrpc::{CodecFormat, ErrorCode};
use precision_attribution::AttributionRecord;
use precision_contract::precision::analysis::v1 as wire;
use precision_operations::OperationsConfig;

#[tokio::test]
async fn invocation_tokens_survive_budget_changes_and_refuse_mutation_or_restart() {
    for codec in [CodecFormat::Proto, CodecFormat::Json] {
        let (harness, parameters) = loaded();
        let who = human("invocation-binding", "alice");
        let client = wire::NativeAnalysisServiceClient::new(
            harness.transport.clone(),
            Harness::config(&who).with_codec_format(codec),
        );
        let before = client
            .get_native_analysis_status(wire::GetNativeAnalysisStatusRequest::default())
            .await
            .unwrap()
            .into_owned();
        client
            .select_native_analysis(wire::SelectNativeAnalysisRequest {
                parameters: parameters.into(),
                expected_revision: before.revision,
                ..Default::default()
            })
            .await
            .unwrap();
        client
            .recompute_selected_analysis_with_response_budget(
                wire::RecomputeSelectedAnalysisRequest::default(),
            )
            .await
            .unwrap();
        let first = client
            .list_native_invocations(wire::ListNativeInvocationsRequest {
                page_size: 1,
                max_page_bytes: Some(4000),
                ..Default::default()
            })
            .await
            .unwrap()
            .into_owned();
        assert_eq!(first.invocations.len(), 1);
        assert_ne!(first.next_page_token, "");
        let continuation = wire::ListNativeInvocationsRequest {
            page_token: first.next_page_token,
            page_size: 7,
            max_page_bytes: Some(8192),
            ..Default::default()
        };
        let stable = client
            .list_native_invocations(continuation.clone())
            .await
            .unwrap()
            .into_owned();
        assert_eq!(stable.invocations, []);
        assert_eq!(stable.refusals, []);
        assert_eq!(stable.next_page_token, "");
        let operations = harness.api.operations();
        let scope = operations
            .request_scope()
            .unwrap()
            .continue_value()
            .expect("test request scope prepared");
        let journal = operations.project().journal();
        let current_revision = journal
            .selection_headers()
            .unwrap()
            .continue_value()
            .expect("test operation completed")
            .revision;
        journal
            .require_selected_reconstruction(
                &std::collections::BTreeSet::new(),
                current_revision,
                scope.context(),
            )
            .unwrap()
            .continue_value()
            .expect("test reconstruction completed");
        client
            .list_native_invocations(continuation.clone())
            .await
            .unwrap();
        client
            .recompute_selected_analysis_with_response_budget(
                wire::RecomputeSelectedAnalysisRequest::default(),
            )
            .await
            .unwrap();
        assert_eq!(
            client
                .list_native_invocations(continuation.clone())
                .await
                .unwrap_err()
                .code,
            ErrorCode::Aborted
        );
        drop(client);
        // The request scope keeps the operations, and so the project, open.
        drop(scope);
        assert_refused_after_restart(harness, &who, codec, continuation).await;
    }
}

/// Reopening the project invalidates an invocation token issued by the previous service.
async fn assert_refused_after_restart(
    harness: Harness,
    who: &AttributionRecord,
    codec: CodecFormat,
    continuation: wire::ListNativeInvocationsRequest,
) {
    let reopened =
        harness.reopened_with_parts(OperationsConfig::builder().build(), attested_native_parts());
    let client = wire::NativeAnalysisServiceClient::new(
        reopened.transport.clone(),
        Harness::config(who).with_codec_format(codec),
    );
    assert_eq!(
        client
            .list_native_invocations(continuation)
            .await
            .unwrap_err()
            .code,
        ErrorCode::Aborted
    );
}
