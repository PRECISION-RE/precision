use precision_disassembly::DocumentError;
use precision_pass_host::PassStop;
use thiserror::Error;

use super::QueryError;

/// Why a code view gives no page.
#[derive(Debug, Error)]
pub enum CodeError {
    /// The request names no code to show.
    #[error(transparent)]
    Refused(#[from] QueryError),
    /// The budget of the query stopped the view.
    #[error("the code view was stopped")]
    Stopped(#[source] PassStop),
}

impl From<PassStop> for CodeError {
    fn from(stop: PassStop) -> Self {
        Self::Stopped(stop)
    }
}

impl From<DocumentError> for CodeError {
    fn from(error: DocumentError) -> Self {
        Self::Stopped(PassStop::from(error))
    }
}
