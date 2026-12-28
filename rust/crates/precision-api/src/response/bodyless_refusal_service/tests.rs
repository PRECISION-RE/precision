use super::*;
use connectrpc::client::{ClientTransport, full_body};
use connectrpc::{ConnectError, ErrorCode, RequestContext, Router, handler_fn};
use http_body_util::BodyExt;
use precision_contract::precision::analysis::v1 as wire;
use precision_resource_bounds::ResourceBounds;
use precision_transport::LocalTransport;
use std::sync::Arc;
use tokio::sync::Notify;

const ISOLATION_TIMEOUT_SECONDS: u64 = 10;

#[tokio::test]
#[expect(
    clippy::too_many_lines,
    reason = "one scenario walked step by step, its order being what it checks"
)]
async fn a_signaled_request_cannot_empty_a_concurrent_independent_response() {
    for json in [false, true] {
        let entered = Arc::new(Notify::new());
        let release = Arc::new(Notify::new());
        let handler_entered = Arc::clone(&entered);
        let handler_release = Arc::clone(&release);
        let router = Router::new()
            .route(
                "test.Response",
                "Refused",
                handler_fn(
                    move |context: RequestContext, _: wire::RecomputeSelectedAnalysisRequest| {
                        let entered = Arc::clone(&handler_entered);
                        let release = Arc::clone(&handler_release);
                        let signal = context
                            .extensions()
                            .get::<BodylessRefusal>()
                            .cloned()
                            .unwrap();
                        async move {
                            signal.require();
                            entered.notify_one();
                            release.notified().await;
                            Err::<connectrpc::Response<wire::GetNativeAnalysisStatusResponse>, _>(
                                ConnectError::new(
                                    ErrorCode::ResourceExhausted,
                                    "unadmitted response",
                                ),
                            )
                        }
                    },
                ),
            )
            .route(
                "test.Response",
                "Served",
                handler_fn(
                    |_: RequestContext, _: wire::RecomputeSelectedAnalysisRequest| async {
                        connectrpc::Response::ok(wire::GetNativeAnalysisStatusResponse {
                            selected_count: 7,
                            ..Default::default()
                        })
                    },
                ),
            );
        let transport =
            LocalTransport::in_process(crate::connect_service(router, &ResourceBounds::default()));
        let request = |method| {
            Request::post(format!("/test.Response/{method}"))
                .header(
                    header::CONTENT_TYPE,
                    if json {
                        "application/json"
                    } else {
                        "application/proto"
                    },
                )
                .body(full_body(if json {
                    Bytes::from_static(b"{}")
                } else {
                    Bytes::new()
                }))
                .unwrap()
        };
        let refused = transport.send(request("Refused"));
        let independent = async {
            entered.notified().await;
            let response = transport.send(request("Served")).await.unwrap();
            release.notify_one();
            response
        };
        let (refused, independent) = tokio::time::timeout(
            std::time::Duration::from_secs(ISOLATION_TIMEOUT_SECONDS),
            async { tokio::join!(refused, independent) },
        )
        .await
        .unwrap();
        let refused = refused.unwrap();
        assert_eq!(refused.status(), StatusCode::TOO_MANY_REQUESTS);
        assert_eq!(
            refused
                .into_body()
                .collect()
                .await
                .unwrap()
                .to_bytes()
                .len(),
            0
        );
        assert_eq!(independent.status(), StatusCode::OK);
        let actual = independent.into_body().collect().await.unwrap().to_bytes();
        let expected = wire::GetNativeAnalysisStatusResponse {
            selected_count: 7,
            ..Default::default()
        };
        let expected = if json {
            connectrpc::codec::encode_json(&expected).unwrap()
        } else {
            connectrpc::codec::encode_proto(&expected).unwrap()
        };
        assert_eq!(actual.as_ref(), expected.as_ref());
    }
}

#[tokio::test]
async fn contained_handler_panics_obey_low_response_capacity_and_keep_the_connection_live() {
    let panic_bytes =
        u64::try_from(precision_transport::constants::PANIC_RESPONSE_BODY.len()).unwrap();
    for capacity in [0, 1, panic_bytes - 1, panic_bytes] {
        for json in [false, true] {
            let router = Router::new()
                .route(
                    "test.Response",
                    "Panic",
                    handler_fn(intentional_handler_panic),
                )
                .route(
                    "test.Response",
                    "Served",
                    handler_fn(
                        |_: RequestContext, _: wire::RecomputeSelectedAnalysisRequest| async {
                            connectrpc::Response::ok(wire::GetNativeAnalysisStatusResponse {
                                selected_count: 7,
                                ..Default::default()
                            })
                        },
                    ),
                );
            let transport = LocalTransport::in_process(crate::connect_service(
                router,
                &ResourceBounds::builder()
                    .api_response_size_bytes(capacity)
                    .build(),
            ));
            let request = |method| {
                Request::post(format!("/test.Response/{method}"))
                    .header(
                        header::CONTENT_TYPE,
                        if json {
                            "application/json"
                        } else {
                            "application/proto"
                        },
                    )
                    .body(full_body(if json {
                        Bytes::from_static(b"{}")
                    } else {
                        Bytes::new()
                    }))
                    .unwrap()
            };
            let response = transport.send(request("Panic")).await.unwrap();
            let status = response.status();
            let body = response.into_body().collect().await.unwrap().to_bytes();
            let alive = transport.send(request("Served")).await.unwrap();
            assert_eq!(alive.status(), StatusCode::OK);
            assert!(
                !alive
                    .into_body()
                    .collect()
                    .await
                    .unwrap()
                    .to_bytes()
                    .is_empty()
            );
            eprintln!("capacity={capacity} json={json} panic_status={status} panic_body={body:?}");
            if capacity < panic_bytes {
                assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
                assert_eq!(body.len(), 0);
            } else {
                assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
                assert_eq!(
                    body.as_ref(),
                    precision_transport::constants::PANIC_RESPONSE_BODY.as_bytes()
                );
            }
        }
    }
}

#[tokio::test]
async fn complete_errors_keep_their_original_wire_bytes_at_exact_capacity() {
    let cause = ConnectError::new(ErrorCode::InvalidArgument, "quoted \"é\\\n\" diagnostic");
    let expected = cause.to_json();
    let bytes = u64::try_from(expected.len()).unwrap();
    for capacity in [bytes - 1, bytes] {
        for json in [false, true] {
            let original = cause.clone();
            let router = Router::new().route(
                "test.Response",
                "Error",
                handler_fn(
                    move |_: RequestContext, _: wire::RecomputeSelectedAnalysisRequest| {
                        let original = original.clone();
                        async move {
                            Err::<connectrpc::Response<wire::GetNativeAnalysisStatusResponse>, _>(
                                original,
                            )
                        }
                    },
                ),
            );
            let transport = LocalTransport::in_process(crate::connect_service(
                router,
                &ResourceBounds::builder()
                    .api_response_size_bytes(capacity)
                    .build(),
            ));
            let request = Request::post("/test.Response/Error")
                .header(
                    header::CONTENT_TYPE,
                    if json {
                        "application/json"
                    } else {
                        "application/proto"
                    },
                )
                .body(full_body(if json {
                    Bytes::from_static(b"{}")
                } else {
                    Bytes::new()
                }))
                .unwrap();
            let response = transport.send(request).await.unwrap();
            let status = response.status();
            assert_eq!(response.headers()[header::CONTENT_TYPE], "application/json");
            let body = response.into_body().collect().await.unwrap().to_bytes();
            if capacity == bytes {
                assert_eq!(status, StatusCode::BAD_REQUEST);
                assert_eq!(body, expected);
            } else {
                assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
                assert_eq!(body.len(), 0);
            }
        }
    }
}

async fn intentional_handler_panic(
    _: RequestContext,
    _: wire::RecomputeSelectedAnalysisRequest,
) -> Result<connectrpc::Response<wire::GetNativeAnalysisStatusResponse>, ConnectError> {
    panic!("intentional response-capacity handler panic")
}
