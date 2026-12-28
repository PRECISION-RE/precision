use std::sync::Mutex;

use connectrpc::client::{ClientBody, ClientConfig};
use connectrpc::{
    CodecFormat, ConnectRpcService, RequestContext, RequestOwner, Router,
    TerminalConnectRpcService, handler_fn,
};
use http::{HeaderMap, HeaderName, HeaderValue};
use precision_contract::precision::analysis::v1 as wire;
use precision_pass_host::{Deadline, PassContext};
use precision_resource_bounds::{
    BoundDeclarations, BoundRole, ResourceBounds, ResourceRunError, RootResourceScope,
};
use precision_transport::LocalTransport;

use super::*;
use crate::request_response_offer::RequestResponseOffer;
use crate::request_target::RequestResources;
use crate::response::bodyless_refusal_service::{SERVED_FULL_BYTES, finish_governed};
use crate::response::request_service_error::Failure;

struct OriginalResources {
    context: PassContext,
    bounds: ResourceBounds,
}

impl RequestResources for OriginalResources {
    fn context(&self) -> &PassContext {
        &self.context
    }

    fn bounds(&self) -> &ResourceBounds {
        &self.bounds
    }
}

fn original_scope(bounds: &ResourceBounds) -> (Arc<RootResourceScope>, LiveMemoryReservation) {
    let declarations: BoundDeclarations = [
        (ResourceBound::PassMemory, BoundRole::Attestation),
        (ResourceBound::PassTimeBudget, BoundRole::Attestation),
    ]
    .into_iter()
    .collect();
    let (root, frame, scratch) =
        RootResourceScope::new(bounds, &declarations, size_of::<RootResourceScope>(), 0).unwrap();
    drop(scratch);
    (root, frame)
}

fn post_request_debit(root: &Arc<RootResourceScope>, bounds: &ResourceBounds) -> u64 {
    let run = root.owner().resources();
    let configured = bounds.limit(ResourceBound::PassMemory);
    match run.check_usage(ResourceBound::PassMemory, &root.memory(), configured) {
        Ok(()) => 0,
        Err(ResourceRunError::Resource(ResourceBoundError::LimitReached {
            attempted,
            limit,
            ..
        })) => {
            assert_eq!(limit, configured);
            attempted - limit
        }
        other => panic!("unexpected accounting result {other:?}"),
    }
}

#[test]
fn original_dynamic_error_is_selected_without_collecting_its_message() {
    let bounds = ResourceBounds::default();
    let (root, _frame) = original_scope(&bounds);
    let context = PassContext::from_root(root, Deadline::starting_now(bounds.pass_time_budget()));
    let diagnostic = RecomputeDiagnostic::prepare(&context).unwrap();
    let make_cause = || precision_operations::OperationError::InputUnreadable {
        path: std::path::PathBuf::from("quoted \"é\" input\n.bin"),
        source: std::io::Error::new(
            std::io::ErrorKind::NotFound,
            "original cause \\ with a quote \"",
        ),
    };
    let expected = crate::ErrorCodes::of(make_cause()).to_json();
    let mut selected = None;
    let cause = make_cause();
    let allocations = allocation_counter::measure(|| {
        selected = Some(diagnostic.operation(cause));
    });
    assert_eq!(allocations.count_total, 0);
    let error = selected.unwrap();
    let source = RecomputeDiagnostic::for_error(&error, Some(&diagnostic)).unwrap();
    assert!(std::ptr::eq(source, diagnostic.as_ref()));
    let wire = DiagnosticResponse {
        error: &error,
        message: source.public_message().unwrap(),
    };
    let measured = ResponseEncoding::measure_json(&wire).unwrap();
    let measured = usize::try_from(measured).unwrap();
    assert_eq!(measured, expected.len());
    let mut output = reserve(&context, 0).unwrap();
    assert_eq!(
        terminal_json(&mut output, &wire, measured).unwrap(),
        expected
    );
}

async fn cancelled_with_metadata(
    _: RequestContext,
    _: wire::RecomputeSelectedAnalysisRequest,
) -> Result<connectrpc::Response<wire::RecomputeSelectedAnalysisResponse>, ConnectError> {
    let mut headers = HeaderMap::new();
    let name = HeaderName::from_static("x-terminal-audit");
    for value in [37, 41] {
        let token = format!("live diagnostic {value}");
        let mut copied = HeaderValue::from_str(&token).unwrap();
        copied.set_sensitive(true);
        headers.append(name.clone(), copied);
    }
    let mut trailers = HeaderMap::new();
    let token = format!("worker completion {}", 43);
    trailers.append("x-terminal-trace", HeaderValue::from_str(&token).unwrap());
    Err(
        ConnectError::canceled(crate::response::SERVER_CANCELLATION_MESSAGE)
            .with_headers(headers)
            .with_trailers(trailers),
    )
}

/// Checks which response headers and trailers reach the client after admission.
fn checked_metadata(
    failure: &ConnectError,
    accept_response: bool,
) -> Option<(Vec<HeaderValue>, HeaderValue)> {
    if accept_response {
        assert_eq!(failure.code, ErrorCode::Canceled);
        let headers: Vec<_> = failure
            .response_headers()
            .get_all("x-terminal-audit")
            .iter()
            .cloned()
            .collect();
        let trailer = failure.trailers()["x-terminal-trace"].clone();
        assert_eq!(headers, ["live diagnostic 37", "live diagnostic 41"]);
        assert_eq!(trailer, "worker completion 43");
        assert!(headers.iter().all(HeaderValue::is_sensitive));
        Some((headers, trailer))
    } else {
        assert_eq!(failure.code, ErrorCode::Unavailable);
        None
    }
}

/// Bytes the adopted metadata of an admitted reply leaves charged.
fn adopted_metadata_bytes() -> usize {
    usize::try_from(map_bytes(4).unwrap()).unwrap()
        + SERVED_FULL_BYTES
        + 4 * 72
        + "x-terminal-audit".len()
        + "trailer-x-terminal-trace".len()
        + 2 * 24
        + "live diagnostic 37".len()
        + "live diagnostic 41".len()
        + "worker completion 43".len()
        + 3 * 32
}

#[tokio::test]
async fn client_error_metadata_survives_body_consumption_and_is_adopted_once() {
    for (codec, keep_clones, accept_response) in [
        (CodecFormat::Proto, true, true),
        (CodecFormat::Json, false, true),
        (CodecFormat::Proto, false, false),
    ] {
        let response_cap =
            crate::response::server_cancellation_length() - u64::from(!accept_response);
        let bounds = ResourceBounds::builder()
            .api_response_size_bytes(response_cap)
            .build();
        let (reference, _reference_frame) = original_scope(&bounds);
        let (root, _root_frame) = original_scope(&bounds);
        let resources = Arc::new(OriginalResources {
            context: PassContext::from_root(
                root.clone(),
                Deadline::starting_now(bounds.pass_time_budget()),
            ),
            bounds,
        });
        let storage = reserve(resources.context(), 1).unwrap();
        let state = Arc::new(RequestResponseState {
            owner: Arc::new(()),
            resources,
            response_offer: RequestResponseOffer::default(),
            terminal_output: Mutex::new(None),
            terminal_diagnostic: std::sync::OnceLock::new(),
            storage,
        });
        let dispatcher: Arc<dyn connectrpc::Dispatcher> = Arc::new(Router::new().route(
            "precision.analysis.v1.NativeAnalysisService",
            "RecomputeSelectedAnalysisWithResponseBudget",
            handler_fn(cancelled_with_metadata),
        ));
        let boundary = TerminalConnectRpcService::new(ConnectRpcService::new(Router::new()));
        let served = tower::service_fn(move |request: http::Request<ClientBody>| {
            let state = state.clone();
            let response = boundary.call_selected(
                request,
                dispatcher.clone(),
                RequestOwner::new(state.clone()),
                Responder(state.clone()),
                std::time::Instant::now(),
                connectrpc::Limits::default(),
            );
            async move {
                let response = response.await.map_err(Failure::Terminal)?;
                finish_governed(
                    state,
                    crate::response::bodyless_refusal_service::served(response),
                    None,
                )
            }
        });
        let client = wire::NativeAnalysisServiceClient::new(
            LocalTransport::in_process(served),
            ClientConfig::new("http://localhost".parse().unwrap()).with_codec_format(codec),
        );
        let result = client
            .recompute_selected_analysis_with_response_budget(
                wire::RecomputeSelectedAnalysisRequest::default(),
            )
            .await;
        let failure = result.expect_err("the selected route returns a typed failure");
        let clones = checked_metadata(&failure, accept_response);
        drop(failure);
        drop(client);
        let (kept, retired) = if keep_clones {
            (clones, None)
        } else {
            (None, clones)
        };
        drop(retired);
        let difference =
            post_request_debit(&root, &bounds) - post_request_debit(&reference, &bounds);
        if accept_response {
            let output = adopted_metadata_bytes();
            assert_eq!(difference, output as u64);
        } else {
            assert_eq!(difference, 0);
        }
        if let Some((headers, trailer)) = kept {
            assert_eq!(headers[0], "live diagnostic 37");
            assert_eq!(trailer, "worker completion 43");
        }
    }
}
