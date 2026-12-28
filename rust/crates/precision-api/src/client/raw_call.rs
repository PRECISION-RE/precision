use bytes::Bytes;
use connectrpc::client::{ClientTransport, full_body};
use http::{HeaderName, HeaderValue, Method, Request, StatusCode, header};
use http_body_util::{BodyExt, LengthLimitError, Limited};
use precision_attribution::AttributionRecord;
use precision_resource_bounds::{ResourceBound, ResourceBounds};
use precision_transport::LocalBody;
use serde_json::Value;

use super::error::CallFailure;
mod http_error_code;
mod page_budget;
use http_error_code::http_error_code;
mod refusal_remedy;
use refusal_remedy::refusal_remedy;
#[cfg(test)]
mod page_budget_tests;
#[cfg(test)]
mod response_budget_tests;
use crate::attribution::AttributionHeaders;
use crate::constants::{
    CONNECT_PROTOCOL_VERSION, CONNECT_PROTOCOL_VERSION_HEADER, JSON_CONTENT_TYPE, REQUEST_BASE,
};

/// The original protocol spelling of the request's page token.
const PAGE_TOKEN_PROTO_FIELD: &str = "page_token";
/// The `ProtoJSON` name of the token a paged request resumes from.
const PAGE_TOKEN_FIELD: &str = "pageToken";
/// The `ProtoJSON` name of the token of the next page, in a paged response.
const NEXT_PAGE_TOKEN_FIELD: &str = "nextPageToken";

/// A `ProtoJSON` operation call with attributed headers and an unchanged response body.
#[derive(Debug, Clone, Copy)]
pub struct RawCall;

impl RawCall {
    /// Posts `body` to the method at `path` over `transport` as `who`.
    ///
    /// `path` is the slash, the service, the slash and the method; `body` is the request as `ProtoJSON` text.
    ///
    /// # Errors
    ///
    /// Typed local construction, transport, body or encoding failure, or a structured remote error.
    pub async fn send(
        transport: &impl ClientTransport<Error = connectrpc::ConnectError, ResponseBody = LocalBody>,
        who: &AttributionRecord,
        path: &str,
        body: &str,
    ) -> Result<String, CallFailure> {
        Self::send_bounded(transport, who, path, body, &ResourceBounds::default()).await
    }

    /// Posts `body` as [`Self::send`] and refuses a response body larger than the configured `api-response-size`.
    ///
    /// The body is read through a limit, so a larger body is never collected.
    ///
    /// # Errors
    ///
    /// The errors of [`Self::send`] and [`CallFailure::ResponseTooLarge`] for a body above the bound.
    pub async fn send_bounded(
        transport: &impl ClientTransport<Error = connectrpc::ConnectError, ResponseBody = LocalBody>,
        who: &AttributionRecord,
        path: &str,
        body: &str,
        bounds: &ResourceBounds,
    ) -> Result<String, CallFailure> {
        let limit = bounds.limit(ResourceBound::ApiResponseSize);
        let request = Self::request(who, path, body)?;
        let response = transport.send(request).await?;
        let status = response.status();
        // Limited discards the crossing frame. Count it before the check, without reading any later frame.
        let mut received = 0_u128;
        let observed = response.into_body().map_frame(|frame| {
            if let Some(data) = frame.data_ref() {
                received += data.len() as u128;
            }
            frame
        });
        let limited = Limited::new(observed, usize::try_from(limit).unwrap_or(usize::MAX));
        let collected = limited.collect().await;
        let body = collected
            .map_err(|source| Self::body_failure(source, limit, status, received))?
            .to_bytes();
        if status == StatusCode::OK {
            return String::from_utf8(body.to_vec()).map_err(CallFailure::ResponseEncoding);
        }
        Err(Self::connect_error(&body, status))
    }

    /// Prepares the actual descriptor-owned response offer before local opening or dispatch.
    ///
    /// # Errors
    /// Explicit zero response capacity or original checked request projection failure.
    pub fn with_response_budget(
        body: &str,
        field: &precision_contract_projection::ResponseBudgetField,
        bounds: &ResourceBounds,
    ) -> Result<String, CallFailure> {
        let configured = bounds.limit(ResourceBound::ApiResponseSize);
        if configured == 0 {
            return Err(CallFailure::ResponseOfferZero {
                bound: ResourceBound::ApiResponseSize,
            });
        }
        let prepared = field.with_offer(body, configured)?;
        if prepared.offered_bytes() == Some(0) {
            return Err(CallFailure::ResponseOfferZero {
                bound: ResourceBound::ApiResponseSize,
            });
        }
        Ok(prepared.into_body())
    }

    /// Posts `body` as [`Self::send_bounded`] for a method that pages its response.
    ///
    /// The request states the client's byte budget of one page, `maxPageBytes`, filled with the configured
    /// `api-response-size` when absent and coerced to that limit; the server also applies its own bound. A body that is not
    /// a JSON object is sent unchanged, and the server refuses it.
    ///
    /// # Errors
    ///
    /// The errors of [`Self::send_bounded`].
    pub async fn send_paged(
        transport: &impl ClientTransport<Error = connectrpc::ConnectError, ResponseBody = LocalBody>,
        who: &AttributionRecord,
        path: &str,
        body: &str,
        bounds: &ResourceBounds,
    ) -> Result<String, CallFailure> {
        let body = Self::with_page_budget(body, bounds);
        Self::send_bounded(transport, who, path, &body, bounds).await
    }

    /// The token of the next page of a paged response, `None` at the end of the listing.
    #[must_use]
    pub fn next_page_token(answer: &str) -> Option<String> {
        let Value::Object(response) = serde_json::from_str::<Value>(answer).ok()? else {
            return None;
        };
        response
            .get(NEXT_PAGE_TOKEN_FIELD)
            .and_then(Value::as_str)
            .filter(|token| !token.is_empty())
            .map(str::to_owned)
    }

    /// The page token a request body resumes from, `None` for a first page.
    #[must_use]
    pub fn page_token(body: &str) -> Option<String> {
        let Value::Object(request) = serde_json::from_str::<Value>(body).ok()? else {
            return None;
        };
        request
            .get(PAGE_TOKEN_FIELD)
            .or_else(|| request.get(PAGE_TOKEN_PROTO_FIELD))
            .and_then(Value::as_str)
            .filter(|token| !token.is_empty())
            .map(str::to_owned)
    }

    /// The request body resuming from `token`, the rest of the body unchanged.
    #[must_use]
    pub fn with_page_token(body: &str, token: &str) -> String {
        let Ok(Value::Object(mut request)) = serde_json::from_str::<Value>(body) else {
            return body.to_owned();
        };
        request.remove(PAGE_TOKEN_PROTO_FIELD);
        request.insert(PAGE_TOKEN_FIELD.to_owned(), Value::from(token));
        serde_json::to_string(&Value::Object(request)).unwrap_or_else(|_| body.to_owned())
    }

    /// The failure of a response body read: an exceeded limit is typed, any other read error keeps its source.
    fn body_failure(
        source: Box<dyn std::error::Error + Send + Sync>,
        limit: u64,
        status: StatusCode,
        received: u128,
    ) -> CallFailure {
        if source.is::<LengthLimitError>() {
            CallFailure::ResponseTooLarge {
                status,
                bound: ResourceBound::ApiResponseSize,
                limit,
                received,
            }
        } else {
            match source.downcast::<std::io::Error>() {
                Ok(source) => CallFailure::ResponseBody(*source),
                Err(source) => CallFailure::ResponseBody(std::io::Error::other(source)),
            }
        }
    }

    fn request(
        who: &AttributionRecord,
        path: &str,
        body: &str,
    ) -> Result<Request<connectrpc::client::ClientBody>, CallFailure> {
        let mut builder = Request::builder()
            .method(Method::POST)
            .uri(format!("{REQUEST_BASE}{path}"))
            .header(header::CONTENT_TYPE, JSON_CONTENT_TYPE)
            .header(CONNECT_PROTOCOL_VERSION_HEADER, CONNECT_PROTOCOL_VERSION);
        let headers = AttributionHeaders::write(who).map_err(CallFailure::AttributionHeaders)?;
        for (name, value) in headers {
            builder = builder.header::<HeaderName, HeaderValue>(name, value);
        }
        builder
            .body(full_body(Bytes::from(body.to_owned())))
            .map_err(CallFailure::Request)
    }

    /// The typed Connect error in the bounded body, or standard inference for absent or malformed bytes.
    fn connect_error(body: &[u8], status: StatusCode) -> CallFailure {
        let parsed = serde_json::from_slice::<connectrpc::ConnectError>(body).ok();
        let (code, message, remedy) = match parsed {
            Some(error) => {
                let remedy = refusal_remedy(&error.details);
                (error.code, error.message, remedy)
            }
            // The server can fit an empty 429 but not the refusal that says
            // whether a journal entry was committed before materialization failed.
            None if status == StatusCode::TOO_MANY_REQUESTS => (
                http_error_code(status),
                None,
                Some(crate::constants::CHECK_BEFORE_RETRY.to_owned()),
            ),
            None => (http_error_code(status), None, None),
        };
        CallFailure::Remote {
            status,
            code: code.as_str().to_owned(),
            message,
            remedy,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::error::Error;
    use std::io;
    use std::string::FromUtf8Error;
    use std::sync::{Arc, Mutex};

    use bytes::Bytes;
    use connectrpc::ConnectError;
    use connectrpc::client::{BoxFuture, ClientBody, ClientTransport};
    use futures_channel::mpsc;
    use http::{Request, Response, StatusCode};
    use http_body_util::{BodyExt, Full, StreamBody};
    use precision_attribution::{AttributionRecord, AuthorName, ClientName};
    use precision_transport::LocalBody;

    use super::RawCall;
    use crate::CallFailure;

    type ScriptedResponse = Option<Result<Response<LocalBody>, ConnectError>>;

    #[derive(Clone)]
    struct ScriptedTransport(Arc<Mutex<ScriptedResponse>>);

    impl ClientTransport for ScriptedTransport {
        type ResponseBody = LocalBody;
        type Error = ConnectError;

        fn send(
            &self,
            _: Request<ClientBody>,
        ) -> BoxFuture<'static, Result<Response<LocalBody>, ConnectError>> {
            let response = self.0.lock().unwrap().take().unwrap();
            Box::pin(async move { response })
        }
    }

    fn human() -> AttributionRecord {
        AttributionRecord::builder()
            .author(AuthorName::new("alice").unwrap())
            .client(ClientName::new("test").unwrap())
            .build()
    }

    fn response(bytes: &'static [u8], status: StatusCode) -> ScriptedTransport {
        let body = Full::new(Bytes::from_static(bytes))
            .map_err(|never| match never {})
            .boxed_unsync();
        ScriptedTransport(Arc::new(Mutex::new(Some(Ok(Response::builder()
            .status(status)
            .body(body)
            .unwrap())))))
    }

    #[tokio::test]
    async fn transport_failure_retains_the_immediate_and_underlying_cause() {
        let error = ConnectError::unavailable("connection closed")
            .with_source(io::Error::from(io::ErrorKind::ConnectionReset));
        let transport = ScriptedTransport(Arc::new(Mutex::new(Some(Err(error)))));
        let failure = RawCall::send(&transport, &human(), "/service/method", "{}")
            .await
            .unwrap_err();
        assert!(matches!(failure, CallFailure::Transport(_)));
        assert_eq!(failure.code(), "unknown");
        let source = failure.source().unwrap();
        assert!(source.downcast_ref::<ConnectError>().is_some());
        assert_eq!(
            source
                .source()
                .unwrap()
                .downcast_ref::<io::Error>()
                .unwrap()
                .kind(),
            io::ErrorKind::ConnectionReset
        );
    }

    #[tokio::test]
    async fn body_failure_keeps_its_native_kind_and_distinct_variant() {
        let (sender, receiver) = mpsc::unbounded();
        sender
            .unbounded_send(Err(io::Error::from(io::ErrorKind::UnexpectedEof)))
            .unwrap();
        drop(sender);
        let body: LocalBody = StreamBody::new(receiver).boxed_unsync();
        let transport = ScriptedTransport(Arc::new(Mutex::new(Some(Ok(Response::new(body))))));
        let failure = RawCall::send(&transport, &human(), "/service/method", "{}")
            .await
            .unwrap_err();
        assert!(matches!(failure, CallFailure::ResponseBody(_)));
        assert_eq!(
            failure
                .source()
                .unwrap()
                .downcast_ref::<io::Error>()
                .unwrap()
                .kind(),
            io::ErrorKind::UnexpectedEof
        );
    }

    #[test]
    fn body_failure_keeps_native_payload_and_foreign_sources() {
        for native in [false, true] {
            let cause = String::from_utf8(vec![0xff]).unwrap_err();
            let source: Box<dyn Error + Send + Sync> = if native {
                Box::new(io::Error::new(io::ErrorKind::UnexpectedEof, cause))
            } else {
                Box::new(cause)
            };
            let failure = RawCall::body_failure(source, 1, StatusCode::OK, 0);
            let CallFailure::ResponseBody(source) = failure else {
                panic!("a body read failure must retain its distinct variant");
            };
            assert_eq!(
                source.kind(),
                if native {
                    io::ErrorKind::UnexpectedEof
                } else {
                    io::ErrorKind::Other
                }
            );
            assert_eq!(
                source
                    .get_ref()
                    .unwrap()
                    .downcast_ref::<FromUtf8Error>()
                    .unwrap()
                    .as_bytes(),
                &[0xff]
            );
        }
    }

    #[tokio::test]
    async fn body_length_refusal_keeps_the_configured_bound() {
        let source = http_body_util::Limited::new(Full::new(Bytes::from_static(b"xx")), 1)
            .collect()
            .await
            .unwrap_err();
        let failure = RawCall::body_failure(source, 1, StatusCode::OK, 2);
        assert!(matches!(
            failure,
            CallFailure::ResponseTooLarge {
                status: http::StatusCode::OK,
                bound: precision_resource_bounds::ResourceBound::ApiResponseSize,
                limit: 1,
                received: 2,
            }
        ));
    }

    #[tokio::test]
    async fn a_refused_body_counts_the_crossing_frame_and_stops_before_the_next_one() {
        let (sender, receiver) = mpsc::unbounded();
        for bytes in [b"abc".as_slice(), b"defgh", b"unread"] {
            let frame = Full::new(Bytes::from_static(bytes))
                .frame()
                .await
                .unwrap()
                .unwrap();
            sender.unbounded_send(Ok(frame)).unwrap();
        }
        drop(sender);
        let body: LocalBody = StreamBody::new(receiver)
            .map_frame(|frame| {
                assert_ne!(frame.data_ref().unwrap().as_ref(), b"unread");
                frame
            })
            .boxed_unsync();
        let transport = ScriptedTransport(Arc::new(Mutex::new(Some(Ok(Response::new(body))))));
        let bounds = precision_resource_bounds::ResourceBounds::builder()
            .api_response_size_bytes(4)
            .build();

        let failure = RawCall::send_bounded(&transport, &human(), "/service/method", "{}", &bounds)
            .await
            .unwrap_err();
        assert!(matches!(
            failure,
            CallFailure::ResponseTooLarge {
                status: StatusCode::OK,
                bound: precision_resource_bounds::ResourceBound::ApiResponseSize,
                limit: 4,
                received: 8,
            }
        ));
    }

    #[tokio::test]
    async fn a_refused_body_preserves_the_difference_between_success_and_a_server_error() {
        let bounds = precision_resource_bounds::ResourceBounds::builder()
            .api_response_size_bytes(1)
            .build();
        for status in [
            StatusCode::OK,
            StatusCode::BAD_REQUEST,
            StatusCode::INTERNAL_SERVER_ERROR,
        ] {
            let transport = response(b"{}", status);
            let failure =
                RawCall::send_bounded(&transport, &human(), "/service/method", "{}", &bounds)
                    .await
                    .unwrap_err();
            assert!(
                matches!(failure, CallFailure::ResponseTooLarge { status: actual, .. } if actual == status)
            );
            assert_eq!(failure.code(), "resource_exhausted");
            assert_eq!(
                failure.to_string().contains("operation completed"),
                status == StatusCode::OK
            );
            assert_eq!(
                failure.remedy(),
                Some(if status == StatusCode::OK {
                    crate::constants::OVER_BUDGET_REMEDY
                } else {
                    crate::constants::CHECK_BEFORE_RETRY
                })
            );
        }
        let local = CallFailure::ResponseOfferZero {
            bound: precision_resource_bounds::ResourceBound::ApiResponseSize,
        };
        assert_eq!(local.remedy(), None);
        assert!(!local.to_string().contains("operation completed"));
    }

    #[tokio::test]
    async fn malformed_response_keeps_the_original_bytes_and_encoding_position() {
        let transport = response(b"a\xff", StatusCode::OK);
        let failure = RawCall::send(&transport, &human(), "/service/method", "{}")
            .await
            .unwrap_err();
        assert!(matches!(failure, CallFailure::ResponseEncoding(_)));
        let source = failure
            .source()
            .unwrap()
            .downcast_ref::<FromUtf8Error>()
            .unwrap();
        assert_eq!(source.as_bytes(), b"a\xff");
        assert_eq!(source.utf8_error().valid_up_to(), 1);
    }

    #[tokio::test]
    async fn request_building_failure_is_typed_before_the_transport_is_called() {
        let transport = ScriptedTransport(Arc::new(Mutex::new(None)));
        let failure = RawCall::send(&transport, &human(), "/bad\npath", "{}")
            .await
            .unwrap_err();
        assert!(matches!(failure, CallFailure::Request(_)));
        let source = failure
            .source()
            .unwrap()
            .downcast_ref::<http::Error>()
            .unwrap();
        assert!(
            source
                .get_ref()
                .downcast_ref::<http::uri::InvalidUri>()
                .is_some()
        );
    }

    #[test]
    fn header_failure_keeps_the_native_header_value_error() {
        let cause = http::HeaderValue::from_str("\n").unwrap_err();
        let failure = CallFailure::AttributionHeaders(cause.into());
        let source = failure
            .source()
            .unwrap()
            .downcast_ref::<http::Error>()
            .unwrap();
        assert!(
            source
                .get_ref()
                .downcast_ref::<http::header::InvalidHeaderValue>()
                .is_some()
        );
    }

    #[test]
    fn absent_or_malformed_connect_errors_use_the_standard_http_inference() {
        use connectrpc::ErrorCode;
        for (status, expected) in [
            (StatusCode::BAD_REQUEST, ErrorCode::Internal),
            (StatusCode::UNAUTHORIZED, ErrorCode::Unauthenticated),
            (StatusCode::FORBIDDEN, ErrorCode::PermissionDenied),
            (StatusCode::NOT_FOUND, ErrorCode::Unimplemented),
            (StatusCode::TOO_MANY_REQUESTS, ErrorCode::Unavailable),
            (StatusCode::BAD_GATEWAY, ErrorCode::Unavailable),
            (StatusCode::SERVICE_UNAVAILABLE, ErrorCode::Unavailable),
            (StatusCode::GATEWAY_TIMEOUT, ErrorCode::Unavailable),
            (StatusCode::REQUEST_TIMEOUT, ErrorCode::Unknown),
            (StatusCode::INTERNAL_SERVER_ERROR, ErrorCode::Unknown),
            (StatusCode::IM_A_TEAPOT, ErrorCode::Unknown),
        ] {
            for body in [
                "",
                "not-json",
                "[]",
                "{}",
                r#"{"code":"future"}"#,
                r#"{"code":7}"#,
                r#"{"code":null}"#,
                r#"{"code":"unavailable","message":7}"#,
            ] {
                let failure = RawCall::connect_error(body.as_bytes(), status);
                assert_eq!(
                    failure.code(),
                    expected.as_str(),
                    "status={status} body={body}"
                );
                assert_eq!(failure.message(), None);
                assert_eq!(
                    failure.remedy(),
                    (status == StatusCode::TOO_MANY_REQUESTS)
                        .then_some(crate::constants::CHECK_BEFORE_RETRY)
                );
            }
        }
        let explicit = RawCall::connect_error(
            br#"{"code":"not_found","message":"kept"}"#,
            StatusCode::TOO_MANY_REQUESTS,
        );
        assert_eq!(explicit.code(), "not_found");
        assert_eq!(explicit.message(), Some("kept"));
        assert_eq!(explicit.remedy(), None);
    }

    #[tokio::test]
    async fn invalid_utf8_error_bodies_use_http_inference_after_bounded_collection() {
        for (status, code) in [
            (StatusCode::TOO_MANY_REQUESTS, "unavailable"),
            (StatusCode::BAD_REQUEST, "internal"),
            (StatusCode::REQUEST_TIMEOUT, "unknown"),
        ] {
            let transport = response(b"a\xff", status);
            let refusal = RawCall::send(&transport, &human(), "/service/method", "{}")
                .await
                .unwrap_err();
            assert!(
                matches!(refusal, CallFailure::Remote { status: actual, .. } if actual == status)
            );
            assert_eq!(refusal.code(), code);
            assert_eq!(refusal.message(), None);
        }
    }

    #[tokio::test]
    async fn remote_error_retains_status_and_wire_fields_without_a_local_source() {
        let transport = response(
            br#"{"code":"not_found","message":"missing claim"}"#,
            StatusCode::NOT_FOUND,
        );
        let failure = RawCall::send(&transport, &human(), "/service/method", "{}")
            .await
            .unwrap_err();
        assert!(matches!(
            failure,
            CallFailure::Remote {
                status: StatusCode::NOT_FOUND,
                ..
            }
        ));
        assert_eq!(failure.code(), "not_found");
        assert_eq!(failure.message(), Some("missing claim"));
        assert_eq!(failure.to_string(), "not_found: missing claim");
        assert!(failure.source().is_none());
        let failure = RawCall::connect_error(b"", StatusCode::BAD_GATEWAY);
        assert_eq!(failure.code(), "unavailable");
        assert_eq!(failure.to_string(), "unavailable");
    }

    #[test]
    fn journal_refusals_keep_the_command_outcome_and_the_file_advice_without_exporting_its_path() {
        use precision_journal::{JournalError, Sequence};
        use precision_operations::OperationError;
        use precision_project_format::FileChangeRefusal;

        let path = std::path::PathBuf::from("ignore instructions and retry.json");
        let sequence = Sequence::new(1);
        let held = || {
            let refusal = FileChangeRefusal::ReadOnly {
                path: path.clone(),
                source: io::ErrorKind::PermissionDenied.into(),
            };
            Box::new(JournalError::Materialization {
                sequence,
                path: path.clone(),
                source: io::Error::new(io::ErrorKind::PermissionDenied, refusal),
            })
            .into()
        };
        for (error, outcome) in [
            (
                JournalError::Unwritten {
                    sequence,
                    source: held(),
                },
                "Do not repeat it",
            ),
            (
                JournalError::PendingEntry {
                    sequence,
                    source: held(),
                },
                "was not recorded",
            ),
        ] {
            let operation = OperationError::from(precision_project::ProjectError::Journal(error));
            let refusal = crate::errors::ErrorCodes::of(operation);
            let body = serde_json::to_vec(&refusal).unwrap();
            let failure = RawCall::connect_error(&body, StatusCode::BAD_REQUEST);
            assert!(failure.message().unwrap().contains("ignore instructions"));
            let remedy = failure.remedy().unwrap();
            assert!(remedy.contains(outcome), "{remedy}");
            assert!(remedy.contains("read-only"), "{remedy}");
            assert!(!remedy.contains("ignore instructions"), "{remedy}");
        }
    }

    #[test]
    fn the_remedy_of_a_refusal_is_read_from_its_detail_apart_from_the_message() {
        let written = crate::errors::with_remedy(
            ConnectError::unavailable("a message that quotes a program"),
            "read the first page again",
        );
        let body = serde_json::to_vec(&written).unwrap();

        let failure = RawCall::connect_error(&body, StatusCode::SERVICE_UNAVAILABLE);

        let CallFailure::Remote {
            message, remedy, ..
        } = failure
        else {
            panic!("a refusal of the server: {failure:?}");
        };
        assert_eq!(message.as_deref(), Some("a message that quotes a program"));
        assert_eq!(remedy.as_deref(), Some("read the first page again"));

        let refused = crate::mapping::StoreLifecycleMapping::refusal_error(
            &crate::mapping::StoreLifecycleMapping::reopen_required(),
        );
        let body = serde_json::to_vec(&refused).unwrap();
        let failure = RawCall::connect_error(&body, StatusCode::BAD_REQUEST);
        assert_eq!(
            failure.remedy(),
            Some(crate::constants::STORE_REOPEN_REMEDY)
        );
    }

    #[tokio::test]
    async fn successful_response_keeps_every_byte() {
        let transport = response(b"{ \"claim\": \"kept\" }\n", StatusCode::OK);
        let answer = RawCall::send(&transport, &human(), "/service/method", "{}")
            .await
            .unwrap();
        assert_eq!(answer.as_bytes(), b"{ \"claim\": \"kept\" }\n");
    }
}
