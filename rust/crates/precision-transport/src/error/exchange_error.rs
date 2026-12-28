use std::sync::Arc;

use thiserror::Error;

use super::transport_error::TransportError;

/// Why a request got no answer from the daemon, told apart by what became of the request.
///
/// It is the source of the error a [`crate::LocalTransport`] of an endpoint gives.
#[derive(Debug, Clone, Error)]
pub enum ExchangeError {
    /// There was no proven connection for the request, which never left this process.
    #[error(transparent)]
    NotConnected(Arc<TransportError>),
    /// Each connection offered the request closed before writing it, so it never left this process.
    #[error(transparent)]
    NotTaken(Arc<hyper::Error>),
    /// A connection took the request and gave no answer: the daemon may have received it and acted on it.
    #[error(transparent)]
    AnswerLost(Arc<hyper::Error>),
}

impl ExchangeError {
    /// Whether a connection took the request, so that the daemon may have acted on it.
    #[must_use]
    pub const fn was_sent(&self) -> bool {
        matches!(self, Self::AnswerLost(_))
    }
}
