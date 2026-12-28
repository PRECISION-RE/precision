//! Complete encoded listing responses include their cursor and every refusal in the byte cap.

use super::support::loaded;
use crate::support::{Harness, human};
use connectrpc::CodecFormat;
use precision_contract::precision::analysis::v1 as wire;

#[tokio::test]
async fn a_complete_claim_page_fits_at_its_exact_wire_length_in_both_codecs() {
    let (harness, parameters) = loaded();
    let who = human("native-wire-fit", "alice");
    for codec in [CodecFormat::Proto, CodecFormat::Json] {
        let client = wire::NativeAnalysisServiceClient::new(
            harness.transport.clone(),
            Harness::config(&who).with_codec_format(codec),
        );
        let produced = client
            .produce_native_analysis(wire::ProduceNativeAnalysisRequest {
                parameters: parameters.clone().into(),
                ..Default::default()
            })
            .await
            .unwrap()
            .into_owned();
        for source in [
            wire::NativeNamespaceSource::Observed,
            wire::NativeNamespaceSource::Confirmed,
        ] {
            let request = wire::ListNativeNamespaceClaimsRequest {
                namespace_id: produced.result.namespace_id.clone(),
                page_size: 1000,
                source: source.into(),
                ..Default::default()
            };
            let complete = client
                .list_native_namespace_claims_from_source(request.clone())
                .await
                .unwrap()
                .into_owned();
            assert_ne!(complete.claims, []);
            assert_eq!(complete.next_page_token, "");
            assert_eq!(complete.source.as_known(), Some(source));
            assert_eq!(
                complete.availability.as_known(),
                Some(wire::NativeSourceAvailability::Available)
            );
            let exact = encoded_length(&complete, codec);
            let fitted = client
                .list_native_namespace_claims_from_source(wire::ListNativeNamespaceClaimsRequest {
                    max_page_bytes: Some(exact),
                    ..request
                })
                .await
                .unwrap()
                .into_owned();
            assert_eq!(fitted, complete);
            assert_eq!(encoded_length(&fitted, codec), exact);
            let below = client
                .list_native_namespace_claims_from_source(wire::ListNativeNamespaceClaimsRequest {
                    namespace_id: produced.result.namespace_id.clone(),
                    page_size: 1000,
                    source: source.into(),
                    max_page_bytes: Some(exact - 1),
                    ..Default::default()
                })
                .await
                .unwrap()
                .into_owned();
            assert!(encoded_length(&below, codec) < exact);
            assert_ne!(below, complete);
        }
    }
}

#[tokio::test]
async fn a_changed_page_budget_resumes_without_skipping_or_repeating_claims() {
    let (harness, parameters) = loaded();
    let who = human("native-changing-budget", "alice");
    for codec in [CodecFormat::Proto, CodecFormat::Json] {
        let client = wire::NativeAnalysisServiceClient::new(
            harness.transport.clone(),
            Harness::config(&who).with_codec_format(codec),
        );
        let produced = client
            .produce_native_analysis(wire::ProduceNativeAnalysisRequest {
                parameters: parameters.clone().into(),
                ..Default::default()
            })
            .await
            .unwrap()
            .into_owned();
        let request = wire::ListNativeNamespaceClaimsRequest {
            namespace_id: produced.result.namespace_id.clone(),
            page_size: 1000,
            ..Default::default()
        };
        let complete = client
            .list_native_namespace_claims_from_source(request.clone())
            .await
            .unwrap()
            .into_owned();
        let single = client
            .list_native_namespace_claims_from_source(wire::ListNativeNamespaceClaimsRequest {
                page_size: 1,
                ..request.clone()
            })
            .await
            .unwrap()
            .into_owned();
        let first_cap = encoded_length(&single, codec);
        let first = client
            .list_native_namespace_claims_from_source(wire::ListNativeNamespaceClaimsRequest {
                max_page_bytes: Some(first_cap),
                ..request.clone()
            })
            .await
            .unwrap()
            .into_owned();
        assert_eq!(first.refusals, []);
        assert_ne!(first.next_page_token, "");
        assert_eq!(encoded_length(&first, codec), first_cap);
        let second_cap = encoded_length(&complete, codec);
        assert_ne!(first_cap, second_cap);
        let remainder = client
            .list_native_namespace_claims_from_source(wire::ListNativeNamespaceClaimsRequest {
                max_page_bytes: Some(second_cap),
                page_token: first.next_page_token,
                ..request
            })
            .await
            .unwrap()
            .into_owned();
        assert_eq!(remainder.refusals, []);
        assert_eq!(remainder.next_page_token, "");
        let mut claims = first.claims;
        claims.extend(remainder.claims);
        assert_eq!(claims, complete.claims);
    }
}

#[tokio::test]
async fn refusal_entries_and_their_cursor_fit_the_response_cap() {
    let (harness, parameters) = loaded();
    let who = human("native-refusal-fit", "alice");
    let client = wire::NativeAnalysisServiceClient::new(
        harness.transport.clone(),
        Harness::config(&who).with_codec_format(CodecFormat::Json),
    );
    let produced = client
        .produce_native_analysis(wire::ProduceNativeAnalysisRequest {
            parameters: parameters.into(),
            ..Default::default()
        })
        .await
        .unwrap()
        .into_owned();
    let cap = 640;
    let page = client
        .list_native_namespace_claims_from_source(wire::ListNativeNamespaceClaimsRequest {
            namespace_id: produced.result.namespace_id.clone(),
            page_size: 1000,
            max_page_bytes: Some(cap),
            ..Default::default()
        })
        .await
        .unwrap()
        .into_owned();
    assert_ne!(page.refusals, []);
    assert!(encoded_length(&page, CodecFormat::Json) <= cap);
}

fn encoded_length(message: &wire::ListNativeNamespaceClaimsResponse, codec: CodecFormat) -> u64 {
    let bytes = match codec {
        CodecFormat::Proto => connectrpc::codec::encode_proto(message).unwrap(),
        CodecFormat::Json => connectrpc::codec::encode_json(message).unwrap(),
        _ => panic!("test codec is not supported"),
    };
    u64::try_from(bytes.len()).unwrap()
}
