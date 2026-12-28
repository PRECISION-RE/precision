use std::convert::Infallible;
use std::future::Future;
use std::ops::ControlFlow;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};

use bytes::Bytes;
use connectrpc::http_body::Body;
use connectrpc::{
    ConnectError, ConnectRpcBody, ConnectRpcService, Dispatcher, Limits, RequestOwner,
    TerminalConnectRpcService, TerminalResponseFailure,
};
use http::{Request, Response, StatusCode, header};
use http_body_util::{BodyExt, Either, Full};
use precision_resource_bounds::{ResourceBound, ResourceBoundError};
use precision_transport::{ServedBody, contain_panics};
use tower::{Service, ServiceExt};

use super::request_service_error::Failure;
use super::terminal::{Responder, TerminalFailure, TerminalStorageError};
use super::{BodylessRefusal, RequestServiceError};
use crate::request_response_state::RequestResponseState;

const RECOMPUTE: &str =
    "/precision.analysis.v1.NativeAnalysisService/RecomputeSelectedAnalysisWithResponseBudget";

/// Connect refusals bounded by the server's unary response capacity.
pub struct BodylessRefusalService<D> {
    inner: ConnectRpcService<D>,
    capacity: u64,
    switchable: Option<crate::SwitchableDispatcher>,
}

impl<D> Clone for BodylessRefusalService<D> {
    fn clone(&self) -> Self {
        Self {
            inner: self.inner.clone(),
            capacity: self.capacity,
            switchable: self.switchable.clone(),
        }
    }
}

impl<D> std::fmt::Debug for BodylessRefusalService<D> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("BodylessRefusalService")
            .finish_non_exhaustive()
    }
}

impl<D: Dispatcher> BodylessRefusalService<D> {
    pub(crate) const fn new(inner: ConnectRpcService<D>, capacity: u64) -> Self {
        Self {
            inner,
            capacity,
            switchable: None,
        }
    }

    pub(crate) fn with_switchable(mut self, switchable: crate::SwitchableDispatcher) -> Self {
        self.switchable = Some(switchable);
        self
    }

    /// Fallback Connect limits used when the service has no selected target.
    #[must_use]
    pub fn limits(&self) -> &Limits {
        self.inner.limits()
    }

    /// Applies the response limit of the selected target or the fallback limit to a Connect refusal.
    fn call_bounded<B>(
        &mut self,
        mut request: Request<B>,
        started: std::time::Instant,
    ) -> <Self as Service<Request<B>>>::Future
    where
        B: Body<Data = Bytes> + Send + 'static,
        B::Error: std::error::Error + Send + Sync + 'static,
    {
        let target = self
            .switchable
            .as_ref()
            .map(crate::SwitchableDispatcher::target);
        let capacity = target.as_ref().map_or(self.capacity, |target| {
            target.bounds().limit(ResourceBound::ApiResponseSize)
        });
        let refusal = BodylessRefusal::default();
        request.extensions_mut().insert(refusal.clone());
        let service = self.inner.clone();
        let selected = tower::service_fn(move |request| {
            let mut service = service.clone();
            let target = target.clone();
            async move {
                match target {
                    Some(target) => {
                        service
                            .call_with_dispatcher(
                                request,
                                target.dispatcher(),
                                None,
                                started,
                                crate::api::request_limits(target.bounds()),
                            )
                            .await
                    }
                    None => service.call(request).await,
                }
            }
        });
        let inner = selected.map_response(|response: Response<ConnectRpcBody>| {
            response.map(|body| match body {
                ConnectRpcBody::Full(body) => Either::Left(body),
                other => Either::Right(other),
            })
        });
        let response = contain_panics(inner).call(request);
        Box::pin(async move {
            let mut response = match response.await {
                Ok(response) => response,
                Err(never) => match never {},
            };
            let bytes = response.body().size_hint().lower();
            let oversized_error = !response.status().is_success() && bytes > capacity;
            if refusal.required() || oversized_error {
                if oversized_error {
                    let cause = ResourceBoundError::LimitReached {
                        bound: ResourceBound::ApiResponseSize,
                        limit: capacity,
                        attempted: bytes,
                    };
                    let body = std::mem::replace(
                        response.body_mut(),
                        ServedBody::new(Full::new(Bytes::new()).map_err(Into::into)),
                    );
                    match body.collect().await {
                        Ok(collected) => {
                            let diagnostic = collected.to_bytes();
                            tracing::warn!(error = ?cause, status = ?response.status(), diagnostic = ?diagnostic, "complete Connect refusal exceeds response capacity");
                        }
                        Err(source) => {
                            tracing::warn!(error = ?cause, status = ?response.status(), error_body = ?source, "Connect refusal body failed after exceeding response capacity");
                        }
                    }
                }
                response = bodyless_response(response);
            }
            Ok(response)
        })
    }
}

impl<D, B> Service<Request<B>> for BodylessRefusalService<D>
where
    D: Dispatcher,
    B: Body<Data = Bytes> + Send + 'static,
    B::Error: std::error::Error + Send + Sync + 'static,
{
    type Response = Response<ServedBody>;
    type Error = RequestServiceError;
    type Future = Pin<Box<dyn Future<Output = Result<Self::Response, Self::Error>> + Send>>;

    #[expect(
        clippy::result_large_err,
        reason = "the error type of the service holds the refused cause without an allocation no account covers"
    )]
    fn poll_ready(&mut self, context: &mut Context<'_>) -> Poll<Result<(), Self::Error>> {
        <ConnectRpcService<D> as Service<Request<B>>>::poll_ready(&mut self.inner, context)
            .map(|result| result.map_err(|never| match never {}))
    }

    fn call(&mut self, request: Request<B>) -> Self::Future {
        let started = std::time::Instant::now();
        let governed = self.switchable.is_some() && request.uri().path() == RECOMPUTE;
        if let Some(switchable) = self.switchable.as_ref().filter(|_| governed) {
            let prepared = match switchable.prepare_request() {
                Ok(ControlFlow::Continue(prepared)) => prepared,
                Ok(ControlFlow::Break(())) => {
                    return Box::pin(std::future::ready(Err(Failure::PriorStop.into())));
                }
                Err(cause) => {
                    return Box::pin(std::future::ready(Err(Failure::Authority(cause).into())));
                }
            };
            let dispatcher = prepared.dispatcher();
            let limits = crate::api::request_limits(prepared.bounds());
            let scope = prepared
                .scope()
                .map(crate::request_target::PreparedRequestScope::response);
            let service = self.inner.clone();
            let boundary: TerminalConnectRpcService<_, Responder> =
                TerminalConnectRpcService::new(service.clone());
            let selected = if let Some(scope) =
                scope.filter(|_| boundary.supports_request(&request))
            {
                let owner = RequestOwner::new(scope.clone());
                let response = boundary.call_selected(
                    request,
                    dispatcher,
                    owner,
                    Responder(scope.clone()),
                    started,
                    limits,
                );
                Box::pin(async move {
                    match response.await {
                        Ok(response) => finish_governed(scope, served(response), None),
                        Err(TerminalResponseFailure::Response {
                            original,
                            failure:
                                TerminalFailure {
                                    failure: TerminalStorageError::Bodyless { headers, capacity },
                                    ..
                                },
                        }) => {
                            tracing::warn!(error = ?capacity, diagnostic = ?original, "complete Connect refusal exceeds response capacity");
                            let mut response = Response::new(empty_body());
                            *response.status_mut() = StatusCode::TOO_MANY_REQUESTS;
                            *response.headers_mut() = headers;
                            finish_governed(scope, response, Some(original))
                        }
                        Err(cause) => Err(Failure::Terminal(cause).into()),
                    }
                }) as Self::Future
            } else {
                let owner = prepared
                    .scope()
                    .map(|scope| RequestOwner::from_erased(scope.owner()));
                let response =
                    service.call_with_dispatcher(request, dispatcher, owner, started, limits);
                Box::pin(async move { response.await.map(served).map_err(|never| match never {}) })
            };
            return selected;
        }
        self.call_bounded(request, started)
    }
}

pub(super) fn served(response: Response<ConnectRpcBody>) -> Response<ServedBody> {
    response.map(|body| match body {
        ConnectRpcBody::Full(body) => boxed_full(body),
        other => ServedBody::new(other.map_err(Into::into)),
    })
}

type ServedBodyError = <ServedBody as Body>::Error;
type ServedFull =
    http_body_util::combinators::MapErr<Full<Bytes>, fn(Infallible) -> ServedBodyError>;

pub(super) const SERVED_FULL_BYTES: usize = size_of::<ServedFull>();

fn boxed_full(body: Full<Bytes>) -> ServedBody {
    ServedBody::new(body.map_err(unreachable_body_error as fn(Infallible) -> ServedBodyError))
}

fn unreachable_body_error(never: Infallible) -> ServedBodyError {
    match never {}
}

fn empty_body() -> ServedBody {
    boxed_full(Full::new(Bytes::new()))
}

#[expect(
    clippy::result_large_err,
    reason = "the refused cause returns to hyper without an allocation no account covers"
)]
pub(super) fn finish_governed(
    scope: Arc<RequestResponseState>,
    response: Response<ServedBody>,
    bodyless: Option<ConnectError>,
) -> Result<Response<ServedBody>, RequestServiceError> {
    let Some((mut output, cause)) = scope.take_terminal_output() else {
        if bodyless.is_some() || !response.status().is_success() {
            return Err(Failure::MissingOutput.into());
        }
        return Ok(response);
    };
    let cause = cause.or(bodyless).ok_or(Failure::MissingOutput)?;
    if let Err(source) = output.adopt() {
        drop(response);
        let failure = TerminalFailure::with_original(scope, cause, source.into());
        return Err(Failure::Terminal(failure).into());
    }
    Ok(response)
}

fn bodyless_response(mut response: Response<ServedBody>) -> Response<ServedBody> {
    *response.status_mut() = StatusCode::TOO_MANY_REQUESTS;
    response.headers_mut().remove(header::CONTENT_ENCODING);
    response.headers_mut().insert(
        header::CONTENT_TYPE,
        http::HeaderValue::from_static("application/json"),
    );
    response
        .headers_mut()
        .insert(header::CONTENT_LENGTH, http::HeaderValue::from_static("0"));
    *response.body_mut() = empty_body();
    response
}

#[cfg(test)]
mod tests;
