use super::recompute_completion::selected_completion_fixture_with_minima;
use super::support::{SERVICE, native_http_call};
use crate::support::{attested_native_parts, human, observed_attested_native_parts, status_of};
use buffa::Message;
use http::{StatusCode, header};
use precision_contract::precision::analysis::v1 as wire;
use precision_fixtures::read_table_rows;
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

#[tokio::test]
async fn budgeted_native_route_refuses_small_offers_and_removed_method_before_effects() {
    for json in [false, true] {
        let calls = Arc::new(AtomicUsize::new(0));
        let harness = selected_completion_fixture_with_minima(
            350_000,
            observed_attested_native_parts(Arc::clone(&calls), Arc::new(|_| {})),
            &[4],
        )
        .await;
        let who = human("native-batch", "alice");
        let operations = harness.api.operations();
        let journal = operations.project().journal();
        let before = status_of(operations);
        let raw_before = journal.with_store_read_for_tests(read_table_rows).unwrap();
        assert_eq!(calls.load(Ordering::SeqCst), 0);
        let original_body = if json { b"{}".to_vec() } else { Vec::new() };
        let absent = native_http_call(
            &harness.transport,
            &who,
            &format!("{SERVICE}/RecomputeSelectedAnalysis"),
            &original_body,
            json,
            false,
        )
        .await;
        assert_eq!(absent.status(), StatusCode::NOT_FOUND);
        let cause: connectrpc::ConnectError = serde_json::from_slice(absent.body()).unwrap();
        assert_eq!(cause.code, connectrpc::ErrorCode::Unimplemented);
        // The fixed cancellation JSON fits in 64 bytes, but the attributed reply and
        // the resulting capacity diagnostic do not. Exercise both admission boundaries.
        let mut bodies: Vec<_> = [0, 1, 64]
            .into_iter()
            .map(|limit| {
                let request = wire::RecomputeSelectedAnalysisRequest {
                    max_response_bytes: Some(limit),
                    ..Default::default()
                };
                if json {
                    serde_json::to_vec(&request).unwrap()
                } else {
                    request.encode_to_vec()
                }
            })
            .collect();
        if json {
            bodies.extend(
                [
                    r#"{"maxResponseBytes":1e1}"#,
                    r#"{"max_response_bytes":1e1}"#,
                    r#"{"maxResponseBytes":"1e1"}"#,
                    r#"{"max_response_bytes":"0"}"#,
                ]
                .map(|body| body.as_bytes().to_vec()),
            );
        }
        for body in bodies {
            let response = native_http_call(
                &harness.transport,
                &who,
                &format!("{SERVICE}/RecomputeSelectedAnalysisWithResponseBudget"),
                &body,
                json,
                true,
            )
            .await;
            assert_eq!(response.status(), StatusCode::TOO_MANY_REQUESTS);
            assert_eq!(response.body().len(), 0);
            assert_eq!(response.headers()[header::CONTENT_TYPE], "application/json");
            assert!(!response.headers().contains_key(header::CONTENT_ENCODING));
            assert_eq!(response.headers()[header::CONTENT_LENGTH], "0");
            assert_eq!(calls.load(Ordering::SeqCst), 0);
            let after = status_of(operations);
            assert_eq!(after.revision, before.revision);
            assert_eq!(after.selected, before.selected);
            assert_eq!(after.catalog, before.catalog);
            assert_eq!(after.attestations, before.attestations);
            assert_eq!(after.owners, before.owners);
            assert!(after.invocations.is_empty());
            assert_eq!(
                raw_before,
                journal.with_store_read_for_tests(read_table_rows).unwrap()
            );
        }
    }
}

#[tokio::test]
async fn budgeted_native_success_keeps_identity_bytes_despite_gzip_negotiation() {
    for json in [false, true] {
        let harness =
            selected_completion_fixture_with_minima(350_000, attested_native_parts(), &[4]).await;
        let who = human("native-batch", "alice");
        let request = wire::RecomputeSelectedAnalysisRequest {
            max_response_bytes: Some(u64::MAX),
            ..Default::default()
        };
        let body = if json {
            serde_json::to_vec(&request).unwrap()
        } else {
            request.encode_to_vec()
        };
        let response = native_http_call(
            &harness.transport,
            &who,
            &format!("{SERVICE}/RecomputeSelectedAnalysisWithResponseBudget"),
            &body,
            json,
            true,
        )
        .await;
        assert_eq!(response.status(), StatusCode::OK);
        assert!(!response.headers().contains_key(header::CONTENT_ENCODING));
        assert!(response.body().len() > 1024);
        assert!(
            response.body().len() as u64
                <= harness
                    .api
                    .operations()
                    .bounds()
                    .limit(precision_resource_bounds::ResourceBound::ApiResponseSize)
        );
        let decoded: wire::RecomputeSelectedAnalysisResponse = if json {
            serde_json::from_slice(response.body()).unwrap()
        } else {
            wire::RecomputeSelectedAnalysisResponse::decode_from_slice(response.body()).unwrap()
        };
        assert_eq!(decoded.results.len(), 1);
        assert!(!decoded.stop.is_set());
        let Some(wire::native_recompute_result::Outcome::Published(published)) =
            &decoded.results[0].outcome
        else {
            panic!("the full admitted native result must publish")
        };
        assert!(published.report.is_set());
        assert!(published.cache.is_set());
        assert_eq!(
            published.read_revision,
            decoded.results[0].observed_revision
        );
        let after = status_of(harness.api.operations());
        assert_eq!(after.invocations.len(), 1);
        assert_eq!(after.catalog.namespaces.len(), 1);
        assert!(
            matches!(published.publication.outcome, Some(wire::native_publication_outcome::Outcome::Stored(ref revision)) if revision.derived == after.revision.derived.get())
        );
    }
}
