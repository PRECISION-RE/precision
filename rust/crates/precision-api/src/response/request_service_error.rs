use connectrpc::TerminalResponseFailure;
use thiserror::Error;

use super::terminal::TerminalFailure;
use crate::request_authority_error::RequestAuthorityError;

/// The service failed before publishing an HTTP response.
#[derive(Debug, Error)]
#[error(transparent)]
pub struct RequestServiceError(#[from] pub(super) Failure);

#[derive(Debug, Error)]
pub(super) enum Failure {
    #[error("the originating projection stopped before request dispatch")]
    PriorStop,
    #[error("the original request authority could not be prepared")]
    Authority(#[from] RequestAuthorityError),
    #[error("the governed Connect response failed")]
    Terminal(#[from] TerminalResponseFailure<TerminalFailure>),
    #[error("the governed response had no pending admission")]
    MissingOutput,
}
