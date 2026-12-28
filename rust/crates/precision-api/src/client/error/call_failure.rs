use std::error::Error as _;
use std::fmt;
use std::io;
use std::iter::successors;
use std::string::FromUtf8Error;

use connectrpc::ConnectError;
use http::StatusCode;
use precision_resource_bounds::ResourceBound;
use precision_transport::ExchangeError;
use thiserror::Error;

use crate::constants::{CHECK_BEFORE_RETRY, OVER_BUDGET_REMEDY, REQUEST_NOT_SENT};

/// A local call failure or the structured error answered by a remote server.
#[derive(Debug, Error)]
pub enum CallFailure {
    /// The request never left for the daemon, which did nothing for it.
    NotSent(#[source] ExchangeError),
    /// The request left and no answer came back: the daemon may have acted on it.
    AnswerLost(#[source] ExchangeError),
    /// The transport gave no evidence of whether the request left.
    Transport(#[source] ConnectError),
    /// The answer of the daemon stopped before its end.
    ResponseBody(#[from] io::Error),
    /// The response bytes are not UTF-8 text.
    ResponseEncoding(#[from] FromUtf8Error),
    /// The response body exceeds the client bound of its size, so it is refused unread past that bound.
    ResponseTooLarge {
        /// Status received before the client stopped collecting the answer.
        status: StatusCode,
        /// The configured bound the response body exceeds.
        bound: ResourceBound,
        /// The configured limit of the bound, in bytes.
        limit: u64,
        /// Data bytes through the first frame that exceeded the limit, including that whole frame.
        received: u128,
    },
    /// No response bytes can be accepted by the configured or explicit client offer.
    ResponseOfferZero {
        /// Original response-size resource bound.
        bound: ResourceBound,
    },
    /// Descriptor-owned response offer projection failed locally.
    ResponseOffer(#[from] precision_contract_projection::ResponseBudgetError),
    /// Attribution could not be encoded in HTTP headers.
    AttributionHeaders(#[source] http::Error),
    /// The HTTP request could not be constructed.
    Request(#[source] http::Error),
    /// The server answered with an unsuccessful HTTP status.
    Remote {
        /// The HTTP status answered by the server.
        status: StatusCode,
        /// The explicit Connect code or its standard inference from HTTP status.
        code: String,
        /// The optional message sent by the server.
        message: Option<String>,
        /// What the product says the caller can do, from the detail of the refusal.
        remedy: Option<String>,
    },
}

impl CallFailure {
    /// The remote Connect code or the corresponding local failure code.
    #[must_use]
    pub fn code(&self) -> &str {
        match self {
            Self::NotSent(_) => "unavailable",
            Self::AnswerLost(_) | Self::ResponseBody(_) | Self::Transport(_) => "unknown",
            Self::ResponseTooLarge { .. } | Self::ResponseOfferZero { .. } => "resource_exhausted",
            Self::ResponseEncoding(_) | Self::Request(_) | Self::ResponseOffer(_) => "internal",
            Self::AttributionHeaders(_) => "invalid_argument",
            Self::Remote { code, .. } => code,
        }
    }

    /// The message sent by the server, absent for local failures.
    #[must_use]
    pub fn message(&self) -> Option<&str> {
        match self {
            Self::Remote { message, .. } => message.as_deref(),
            Self::NotSent(_)
            | Self::AnswerLost(_)
            | Self::Transport(_)
            | Self::ResponseBody(_)
            | Self::ResponseTooLarge { .. }
            | Self::ResponseOfferZero { .. }
            | Self::ResponseOffer(_)
            | Self::ResponseEncoding(_)
            | Self::AttributionHeaders(_)
            | Self::Request(_) => None,
        }
    }

    /// What the caller can do about the operation or the refusal of its answer.
    #[must_use]
    pub fn remedy(&self) -> Option<&str> {
        match self {
            Self::Remote { remedy, .. } => remedy.as_deref(),
            Self::ResponseTooLarge {
                status: StatusCode::OK,
                ..
            } => Some(OVER_BUDGET_REMEDY),
            Self::ResponseTooLarge { .. } => Some(CHECK_BEFORE_RETRY),
            _ => None,
        }
    }

    /// A message without its status code. Transport failures include the chain of causes.
    #[must_use]
    pub fn account(&self) -> Option<String> {
        let detail = self.detail()?;
        match self {
            Self::NotSent(_) | Self::AnswerLost(_) | Self::ResponseBody(_) | Self::Transport(_) => {
                let causes = successors(self.source(), |cause| (*cause).source());
                Some(causes.fold(detail, |told, cause| format!("{told}: {cause}")))
            }
            _ => Some(detail),
        }
    }

    /// The same detail is used by the command line and by structured consumers.
    fn detail(&self) -> Option<String> {
        Some(match self {
            Self::NotSent(_) => REQUEST_NOT_SENT.to_owned(),
            Self::AnswerLost(_) => {
                format!("the request was sent and its answer was lost. {CHECK_BEFORE_RETRY}")
            }
            Self::ResponseBody(_) => format!("the answer was cut short. {CHECK_BEFORE_RETRY}"),
            Self::Transport(_) => format!("delivery is uncertain. {CHECK_BEFORE_RETRY}"),
            Self::ResponseEncoding(source) => format!("the answer is not text: {source}"),
            Self::ResponseTooLarge {
                status,
                bound,
                limit,
                received,
            } => {
                let size = format!(
                    "the response body exceeds {} of {limit} bytes. The client received {received} bytes before it stopped",
                    bound.name()
                );
                if *status == StatusCode::OK {
                    format!(
                        "the operation completed. {size}. Check the project before repeating a change."
                    )
                } else {
                    format!(
                        "the server returned HTTP {} and {size}. {CHECK_BEFORE_RETRY}",
                        status.as_u16()
                    )
                }
            }
            Self::ResponseOfferZero { bound } => {
                format!("the response-byte offer for {} is zero", bound.name())
            }
            Self::ResponseOffer(source) => {
                format!("response-byte offer projection failed: {source}")
            }
            Self::AttributionHeaders(source) | Self::Request(source) => source.to_string(),
            Self::Remote { message, .. } => return message.clone(),
        })
    }
}

impl fmt::Display for CallFailure {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.code())?;
        if let Some(detail) = self.detail() {
            write!(formatter, ": {detail}")?;
        }
        Ok(())
    }
}

/// A failure of the transport, by what it says became of the request.
///
/// A failure that says nothing of it is no proof that nothing happened.
impl From<ConnectError> for CallFailure {
    fn from(failure: ConnectError) -> Self {
        let exchange = failure
            .source()
            .and_then(|source| source.downcast_ref::<ExchangeError>());
        match exchange {
            Some(exchange) if !exchange.was_sent() => Self::NotSent(exchange.clone()),
            Some(exchange) => Self::AnswerLost(exchange.clone()),
            None => Self::Transport(failure),
        }
    }
}

#[cfg(test)]
mod tests;
