//! The admitted terminal response of a recompute, its refusals and its diagnostic.
#![expect(
    clippy::result_large_err,
    reason = "a bodyless refusal and a refused output carry admitted headers and the cause back to the caller, \
              and boxing them would allocate outside the account when no capacity is left"
)]

mod admitted_bytes;
mod metadata;
mod recompute_diagnostic;
mod storage_error;
#[cfg(test)]
mod tests;

use std::fmt;
use std::sync::Arc;

use connectrpc::{
    ConnectError, ErrorCode, PreparedTerminalResponder, TerminalResponder, TerminalResponse,
    TerminalResponseBuildFailure, TerminalResponseBuilder, TerminalResponseFailure,
};
use http::{HeaderMap, HeaderValue, header};
use precision_resource_bounds::{LiveMemoryReservation, ResourceBound, ResourceBoundError};

use crate::mapping::ResponseEncoding;
use crate::request_response_error::RequestResponseError;
use crate::request_response_state::RequestResponseState;
use admitted_bytes::{requested, reserve, terminal_json};
use metadata::{Metadata, map_bytes};

use recompute_diagnostic::DiagnosticResponse;
pub(crate) use recompute_diagnostic::RecomputeDiagnostic;
pub(crate) use storage_error::TerminalStorageError;

/// Uses the fixed cancellation and timeout responses without encoding a new body.
fn known_terminal_body(
    error: &ConnectError,
    diagnostic: Option<&RecomputeDiagnostic>,
) -> Option<bytes::Bytes> {
    match (
        error.code,
        error.message.as_deref(),
        error.details.is_empty(),
    ) {
        (ErrorCode::Canceled, None, true)
            if diagnostic.is_some_and(RecomputeDiagnostic::is_cancellation) =>
        {
            Some(super::server_cancellation_body())
        }
        (ErrorCode::Canceled, Some(super::SERVER_CANCELLATION_MESSAGE), true) => {
            Some(super::server_cancellation_body())
        }
        (ErrorCode::DeadlineExceeded, Some("request timeout"), true) => {
            Some(bytes::Bytes::from_static(
                br#"{"code":"deadline_exceeded","message":"request timeout"}"#,
            ))
        }
        _ => None,
    }
}

#[derive(Clone)]
pub(super) struct Responder(pub(super) Arc<RequestResponseState>);

pub(super) struct PreparedResponder {
    headers: HeaderMap,
    output: Option<LiveMemoryReservation>,
    _frame: LiveMemoryReservation,
    request: Arc<RequestResponseState>,
}

#[derive(thiserror::Error)]
#[error("the service could not complete the terminal response")]
pub(crate) struct TerminalFailure {
    #[source]
    pub(super) failure: TerminalStorageError,
    _request: Arc<RequestResponseState>,
}

impl fmt::Debug for TerminalFailure {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("TerminalFailure")
            .field("failure", &self.failure)
            .finish_non_exhaustive()
    }
}

impl Responder {
    fn prepare_response(&self) -> Result<PreparedResponder, TerminalStorageError> {
        let context = self.0.resources.context();
        let frame = size_of::<PreparedResponder>()
            .checked_add(size_of::<
                Result<TerminalResponse, TerminalResponseFailure<TerminalFailure>>,
            >())
            .and_then(|bytes| bytes.checked_add(ResponseEncoding::json_state_bytes()))
            .and_then(|bytes| bytes.checked_add(size_of::<Option<Arc<RecomputeDiagnostic>>>()))
            .and_then(|bytes| bytes.checked_add(size_of::<Option<DiagnosticResponse<'_>>>()))
            .ok_or(TerminalStorageError::Layout)?;
        let frame = reserve(context, requested(frame)?)?;
        let output_bytes = map_bytes(2)?
            .checked_add(requested(
                super::bodyless_refusal_service::SERVED_FULL_BYTES,
            )?)
            .ok_or(TerminalStorageError::Layout)?;
        let output = reserve(context, output_bytes)?;
        let headers = HeaderMap::try_with_capacity(2)?;
        let diagnostic = RecomputeDiagnostic::prepare(context)?;
        self.0
            .terminal_diagnostic
            .set(diagnostic)
            .map_err(|_| TerminalStorageError::DuplicateOutput)?;
        Ok(PreparedResponder {
            headers,
            output: Some(output),
            _frame: frame,
            request: self.0.clone(),
        })
    }
}

impl TerminalResponder for Responder {
    type Error = TerminalFailure;
    type Prepared = PreparedResponder;

    fn prepare(&self) -> Result<Self::Prepared, Self::Error> {
        self.prepare_response().map_err(|failure| TerminalFailure {
            failure,
            _request: self.0.clone(),
        })
    }
}

impl PreparedResponder {
    fn install_output(
        &mut self,
        cause: Option<ConnectError>,
    ) -> Result<(), (TerminalStorageError, Option<ConnectError>)> {
        let Some(output) = self.output.take() else {
            return Err((TerminalStorageError::MissingRegistration, cause));
        };
        self.request
            .install_terminal_output(output, cause)
            .map_err(|(output, cause)| {
                self.output = Some(output);
                (TerminalStorageError::DuplicateOutput, cause)
            })
    }

    fn encode(
        &mut self,
        error: &ConnectError,
        builder: TerminalResponseBuilder,
    ) -> Result<TerminalResponse, TerminalStorageError> {
        let diagnostic = RecomputeDiagnostic::for_error(error, self.request.terminal_diagnostic());
        let offer_refusal = diagnostic
            .and_then(RecomputeDiagnostic::offer_refusal)
            .or_else(|| {
                let source = error.source_arc()?;
                source
                    .downcast_ref::<RequestResponseError>()?
                    .terminal_limit()
            });
        if let Some(cause) = offer_refusal {
            return self.refuse_without_body(cause);
        }
        let server = self
            .request
            .resources
            .bounds()
            .limit(ResourceBound::ApiResponseSize);
        let capacity = self.request.response_capacity().unwrap_or(server);
        let terminal = known_terminal_body(error, diagnostic);
        let streamed = diagnostic
            .as_ref()
            .and_then(|cause| cause.public_message())
            .map(|message| DiagnosticResponse { error, message });
        let length = match &terminal {
            Some(body) => requested(body.len())?,
            None => match &streamed {
                Some(message) => ResponseEncoding::measure_json(message)?,
                None => ResponseEncoding::measure_json(error)?,
            },
        };
        if length > capacity {
            let cause = ResourceBoundError::LimitReached {
                bound: ResourceBound::ApiResponseSize,
                limit: capacity,
                attempted: length,
            };
            if self
                .request
                .terminal_diagnostic()
                .is_some_and(|reply| reply.is_admitted())
            {
                return Err(TerminalStorageError::Capacity(cause));
            }
            return self.refuse_without_body(cause);
        }
        let output = self
            .output
            .as_mut()
            .ok_or(TerminalStorageError::MissingRegistration)?;
        let body = if let Some(body) = terminal {
            body
        } else {
            let length = usize::try_from(length).map_err(|_| TerminalStorageError::Layout)?;
            if let Some(message) = &streamed {
                terminal_json(output, message, length)?
            } else {
                terminal_json(output, error, length)?
            }
        };
        let metadata = error
            .response_headers()
            .len()
            .checked_add(error.trailers().len())
            .ok_or(TerminalStorageError::Layout)?;
        if metadata > 1 {
            let capacity = metadata
                .checked_add(1)
                .ok_or(TerminalStorageError::Layout)?;
            output.grow(map_bytes(capacity)?)?;
            let next = HeaderMap::try_with_capacity(capacity)?;
            drop(std::mem::replace(&mut self.headers, next));
            if !output.try_shrink(map_bytes(2)?)? {
                return Err(TerminalStorageError::MissingRegistration);
            }
        }
        let metadata = Metadata::new(
            std::mem::take(&mut self.headers),
            self.request.resources.context(),
            output,
        );
        let response =
            builder
                .complete(error, body, metadata)
                .map_err(|failure| match failure {
                    TerminalResponseBuildFailure::Metadata(cause) => cause,
                    TerminalResponseBuildFailure::EmptyInputBody
                    | TerminalResponseBuildFailure::EmptyFinishedBody
                    | TerminalResponseBuildFailure::ChangedBody => {
                        TerminalStorageError::BuilderProtocol
                    }
                })?;
        Ok(response)
    }

    fn refuse_without_body(
        &mut self,
        capacity: ResourceBoundError,
    ) -> Result<TerminalResponse, TerminalStorageError> {
        self.headers.try_append(
            header::CONTENT_TYPE,
            HeaderValue::from_static("application/json"),
        )?;
        self.headers
            .try_append(header::CONTENT_LENGTH, HeaderValue::from_static("0"))?;
        Err(TerminalStorageError::Bodyless {
            headers: std::mem::take(&mut self.headers),
            capacity,
        })
    }
}

impl PreparedTerminalResponder for PreparedResponder {
    type Error = TerminalFailure;

    fn respond(
        mut self,
        original: ConnectError,
        builder: TerminalResponseBuilder,
    ) -> Result<TerminalResponse, TerminalResponseFailure<Self::Error>> {
        let finished = self.encode(&original, builder);
        match finished {
            Ok(response) => match self.install_output(Some(original)) {
                Ok(()) => Ok(response),
                Err((failure, Some(original))) => Err(TerminalFailure::with_original(
                    self.request.clone(),
                    original,
                    failure,
                )),
                Err((failure, None)) => Err(TerminalResponseFailure::Preparation {
                    failure: TerminalFailure {
                        failure,
                        _request: self.request.clone(),
                    },
                }),
            },
            Err(failure) => {
                let failure = if matches!(failure, TerminalStorageError::Bodyless { .. }) {
                    match self.install_output(None) {
                        Ok(()) => failure,
                        Err((failure, _)) => failure,
                    }
                } else {
                    failure
                };
                Err(TerminalFailure::with_original(
                    self.request.clone(),
                    original,
                    failure,
                ))
            }
        }
    }
}

impl TerminalFailure {
    pub(super) fn with_original(
        request: Arc<RequestResponseState>,
        original: ConnectError,
        failure: TerminalStorageError,
    ) -> TerminalResponseFailure<Self> {
        TerminalResponseFailure::response(
            original,
            Self {
                failure,
                _request: request,
            },
        )
    }
}
