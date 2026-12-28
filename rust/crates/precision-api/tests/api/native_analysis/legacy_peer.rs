use super::support::{FrozenNativeHandler, RecordedTransport, SERVICE};
use crate::support::{Harness, counted_attested_native_parts, human, status_of};
use buffa::Message;
use connectrpc::{CodecFormat, ConnectRpcService, ErrorCode};
use precision_contract::precision::analysis::v1 as current;
use precision_fixtures::legacy_contract::precision::analysis::v1 as frozen;
use precision_fixtures::{legacy_contract, read_table_rows};
use precision_operations::OperationsConfig;
use precision_transport::LocalTransport;
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

#[tokio::test]
async fn frozen_peers_refuse_explicit_source_listing_without_a_method_fallback() {
    let (harness, _) = super::support::loaded();
    let who = human("source-old-peer", "alice");
    for codec in [CodecFormat::Proto, CodecFormat::Json] {
        let calls = Arc::new(AtomicUsize::new(0));
        let peer = frozen::NativeAnalysisServiceServer::new(FrozenNativeHandler::new(
            harness.transport.clone(),
            Arc::clone(&calls),
        ));
        let transport =
            RecordedTransport::new(LocalTransport::in_process(ConnectRpcService::new(peer)));
        let updated = current::NativeAnalysisServiceClient::new(
            transport.clone(),
            Harness::config(&who).with_codec_format(codec),
        );
        let namespaces = updated
            .list_native_namespaces_from_source(current::ListNativeNamespacesRequest {
                source: current::NativeNamespaceSource::Confirmed.into(),
                ..Default::default()
            })
            .await
            .unwrap_err();
        let claims = updated
            .list_native_namespace_claims_from_source(current::ListNativeNamespaceClaimsRequest {
                namespace_id: "0".repeat(64),
                source: current::NativeNamespaceSource::Confirmed.into(),
                ..Default::default()
            })
            .await
            .unwrap_err();
        let evidence = updated
            .list_native_namespace_evidence_from_source(
                current::ListNativeNamespaceEvidenceRequest {
                    namespace_id: "0".repeat(64),
                    source: current::NativeNamespaceSource::Confirmed.into(),
                    kind: current::NativeEvidenceKind::Read.into(),
                    ..Default::default()
                },
            )
            .await
            .unwrap_err();
        assert_eq!(namespaces.code, ErrorCode::Unimplemented);
        assert_eq!(claims.code, ErrorCode::Unimplemented);
        assert_eq!(evidence.code, ErrorCode::Unimplemented);
        assert_eq!(calls.load(Ordering::SeqCst), 0);
        assert_eq!(
            transport.paths(),
            [
                format!("{SERVICE}/ListNativeNamespacesFromSource"),
                format!("{SERVICE}/ListNativeNamespaceClaimsFromSource"),
                format!("{SERVICE}/ListNativeNamespaceEvidenceFromSource")
            ]
        );
    }
}

#[tokio::test]
#[expect(
    clippy::too_many_lines,
    reason = "one scenario walked step by step, its order being what it checks"
)]
async fn a_frozen_old_peer_refuses_the_new_identity_without_native_effects_or_fallback() {
    assert_eq!(
        precision_binary_model::InputIdentity::of_content(legacy_contract::descriptor_bytes())
            .to_string(),
        "58743bd2b6afdb396ee2b373e58297a4603f847988c567e02a01f6c0b49303ba"
    );
    assert_eq!(
        frozen::RecomputeSelectedAnalysisRequest::default()
            .try_encode_to_vec()
            .unwrap()
            .len(),
        0,
    );
    let new_path = format!("{SERVICE}/RecomputeSelectedAnalysisWithResponseBudget");
    let old_path = format!("{SERVICE}/RecomputeSelectedAnalysis");
    let who = human("frozen-peer", "alice");
    for codec in [CodecFormat::Proto, CodecFormat::Json] {
        let decoder_calls = Arc::new(AtomicUsize::new(0));
        let old_calls = Arc::new(AtomicUsize::new(0));
        let harness = Harness::with_parts(
            OperationsConfig::builder().build(),
            counted_attested_native_parts(Arc::clone(&decoder_calls)),
        );
        let operations = harness.api.operations();
        let path = harness.directory.root().join("frozen-native.exe");
        std::fs::write(&path, precision_fixtures::import_thunk_image()).unwrap();
        let input = operations
            .load_input(&path, &who)
            .unwrap()
            .continue_value()
            .expect("test operation completed")
            .image()
            .identity();
        let revision = status_of(operations).revision;
        operations
            .select_native_analysis(input, &[], 4, revision, &who)
            .unwrap()
            .continue_value()
            .expect("test operation completed");
        let before = status_of(operations);
        let before_rows = operations
            .project()
            .journal()
            .with_store_read_for_tests(read_table_rows)
            .unwrap();
        let peer = frozen::NativeAnalysisServiceServer::new(FrozenNativeHandler::new(
            harness.transport.clone(),
            Arc::clone(&old_calls),
        ));
        let transport =
            RecordedTransport::new(LocalTransport::in_process(ConnectRpcService::new(peer)));
        let mut attempts = Vec::new();
        for limit in [1_usize, 4096] {
            let config = Harness::config(&who)
                .with_codec_format(codec)
                .with_default_max_message_size(limit);
            let updated = current::NativeAnalysisServiceClient::new(transport.clone(), config);
            let refusal = updated
                .recompute_selected_analysis_with_response_budget(
                    current::RecomputeSelectedAnalysisRequest {
                        max_response_bytes: Some(limit as u64),
                        ..Default::default()
                    },
                )
                .await
                .unwrap_err();
            let after = status_of(operations);
            let after_rows = operations
                .project()
                .journal()
                .with_store_read_for_tests(read_table_rows)
                .unwrap();
            eprintln!(
                "frozen peer codec={codec:?} limit={limit} old_calls={} decoder_calls={} all_table_bytes_equal={}",
                old_calls.load(Ordering::SeqCst),
                decoder_calls.load(Ordering::SeqCst),
                after_rows == before_rows
            );
            assert_eq!(
                refusal.code,
                if limit == 1 {
                    ErrorCode::ResourceExhausted
                } else {
                    ErrorCode::Unimplemented
                }
            );
            attempts.push(new_path.clone());
            assert_eq!(transport.paths(), attempts);
            assert_eq!(old_calls.load(Ordering::SeqCst), 0);
            assert_eq!(decoder_calls.load(Ordering::SeqCst), 0);
            assert_eq!(after.revision, before.revision);
            assert_eq!(after.catalog, before.catalog);
            assert_eq!(after.selected, before.selected);
            assert_eq!(after.attestations, before.attestations);
            assert_eq!(after.owners, before.owners);
            assert!(after.invocations.is_empty());
            assert_eq!(after_rows, before_rows);
        }
        let legacy = frozen::NativeAnalysisServiceClient::new(
            transport.clone(),
            Harness::config(&who).with_codec_format(codec),
        );
        let reply = legacy
            .recompute_selected_analysis(frozen::RecomputeSelectedAnalysisRequest::default())
            .await
            .unwrap()
            .into_owned();
        assert_eq!(old_calls.load(Ordering::SeqCst), 1);
        assert!(decoder_calls.load(Ordering::SeqCst) > 0);
        assert_eq!(reply.results.len(), 1);
        assert!(!reply.stop.is_set());
        assert!(
            matches!(&reply.results[0].outcome, Some(frozen::native_recompute_result::Outcome::Published(result)) if !result.report.functions.is_empty())
        );
        assert_eq!(status_of(operations).invocations.len(), 1);
        attempts.push(old_path.clone());
        assert_eq!(transport.paths(), attempts);
        eprintln!(
            "frozen peer positive control codec={codec:?} old_calls={} decoder_calls={} complete_results={}",
            old_calls.load(Ordering::SeqCst),
            decoder_calls.load(Ordering::SeqCst),
            reply.results.len()
        );
    }
}
