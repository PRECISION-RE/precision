//! Request budgets apply before typed decoding and journal mutation.

use buffa::Message;
use connectrpc::{CompressionPolicy, ErrorCode};
use precision_api::{ElementMapping, RawCall};
use precision_claims::Element;
use precision_contract::precision::annotation::v1::{
    AnnotationServiceClient, CommentAddressRequest, GetClaimsRequest,
};
use precision_operations::OperationsConfig;
use precision_resource_bounds::ResourceBounds;
use precision_types::TypeId;

use crate::support::{Harness, code_of, code_reference, human};

fn bounded(bounds: ResourceBounds) -> Harness {
    Harness::with_config(OperationsConfig::builder().bounds(bounds).build())
}

fn query() -> GetClaimsRequest {
    GetClaimsRequest {
        subject: ElementMapping::subject_reference(Element::Type {
            type_id: TypeId::from_digest([8; 32]),
        })
        .into(),
        ..GetClaimsRequest::default()
    }
}

#[test]
fn service_budgets_preserve_independent_configured_values() {
    let harness = bounded(
        ResourceBounds::builder()
            .api_request_size_bytes(123)
            .api_decode_memory_bytes(456)
            .build(),
    );
    let service = harness.api.service();
    assert_eq!(service.limits().max_request_body_size(), 123);
    assert_eq!(service.limits().max_message_size(), 123);
    assert_eq!(service.limits().element_memory_limit(), 456);
}

#[tokio::test]
async fn exact_binary_request_size_is_accepted_and_one_byte_less_refuses() {
    let request = query();
    let size = request.encode_to_vec().len() as u64;
    for (limit, accepted) in [(size, true), (size - 1, false)] {
        let harness = bounded(
            ResourceBounds::builder()
                .api_request_size_bytes(limit)
                .build(),
        );
        let result = harness
            .annotation(&human("cli", "alice"))
            .get_claims(request.clone())
            .await;
        if accepted {
            assert_eq!(
                result.unwrap().into_owned().claims,
                [] as [precision_contract::precision::annotation::v1::ClaimRecord; 0]
            );
        } else {
            assert_eq!(code_of(result), ErrorCode::ResourceExhausted);
        }
    }
}

#[tokio::test]
async fn exact_json_body_size_counts_whitespace_before_decoding() {
    let body = serde_json::to_string(&query()).unwrap();
    let harness = bounded(
        ResourceBounds::builder()
            .api_request_size_bytes(body.len() as u64)
            .build(),
    );
    let who = human("cli", "alice");
    let path = "/precision.annotation.v1.AnnotationService/GetClaims";
    assert!(
        RawCall::send(&harness.transport, &who, path, &body)
            .await
            .is_ok()
    );
    let error = RawCall::send(&harness.transport, &who, path, &(body + " "))
        .await
        .unwrap_err();
    assert_eq!(error.code(), "resource_exhausted");
}

#[test]
fn configured_decode_budget_refuses_repeated_message_amplification() {
    use precision_contract::precision::annotation::v1::TargetSetAssertion;
    use precision_contract::precision::location::v1::StagedAddress;

    let request = TargetSetAssertion {
        members: vec![StagedAddress::default()],
        ..TargetSetAssertion::default()
    };
    let encoded = request.encode_to_vec();
    assert_eq!(encoded.len(), 2);
    let small = bounded(ResourceBounds::builder().api_decode_memory_bytes(0).build());
    let error = small
        .api
        .service()
        .limits()
        .decode_options()
        .decode_from_slice::<TargetSetAssertion>(&encoded)
        .unwrap_err();
    assert_eq!(error, buffa::DecodeError::ElementMemoryLimitExceeded);
    let large = bounded(
        ResourceBounds::builder()
            .api_decode_memory_bytes(4096)
            .build(),
    );
    let decoded = large
        .api
        .service()
        .limits()
        .decode_options()
        .decode_from_slice::<TargetSetAssertion>(&encoded)
        .unwrap();
    assert_eq!(decoded, request);
}

#[tokio::test]
async fn compressed_requests_cannot_exceed_the_decompressed_message_budget() {
    let harness = bounded(
        ResourceBounds::builder()
            .api_request_size_bytes(256)
            .build(),
    );
    let request = CommentAddressRequest {
        element: code_reference(&"0".repeat(64)).into(),
        text: "a".repeat(4096),
        ..CommentAddressRequest::default()
    };
    assert!(request.encode_to_vec().len() > 256);
    let config = Harness::config(&human("cli", "alice"))
        .compress_requests("gzip")
        .with_compression_policy(CompressionPolicy::default().with_min_size(0));
    let result = AnnotationServiceClient::new(harness.transport.clone(), config)
        .comment_address(request)
        .await;
    assert_eq!(code_of(result), ErrorCode::ResourceExhausted);
    assert_eq!(
        harness
            .api
            .operations()
            .project()
            .journal()
            .last_sequence()
            .unwrap()
            .get(),
        0
    );
}

#[tokio::test]
async fn oversized_writes_never_mutate_and_small_writes_still_work() {
    let harness = bounded(
        ResourceBounds::builder()
            .api_request_size_bytes(512)
            .build(),
    );
    let who = human("cli", "alice");
    let input = harness.load_small_image(&who).await;
    let before = harness
        .api
        .operations()
        .project()
        .journal()
        .last_sequence()
        .unwrap();
    let request = |text: String| CommentAddressRequest {
        element: code_reference(&input).into(),
        text,
        ..CommentAddressRequest::default()
    };
    let error = harness
        .annotation(&who)
        .comment_address(request("x".repeat(1024)))
        .await;
    assert_eq!(code_of(error), ErrorCode::ResourceExhausted);
    assert_eq!(
        harness
            .api
            .operations()
            .project()
            .journal()
            .last_sequence()
            .unwrap(),
        before
    );
    harness
        .annotation(&who)
        .comment_address(request("small".into()))
        .await
        .unwrap();
    assert!(
        harness
            .api
            .operations()
            .project()
            .journal()
            .last_sequence()
            .unwrap()
            > before
    );
}
