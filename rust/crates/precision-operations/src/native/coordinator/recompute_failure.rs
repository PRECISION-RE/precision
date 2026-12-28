use precision_error_cause::Cause;
use thiserror::Error;

/// Global coordinator stop preserving every already completed per-item outcome.
#[derive(Debug, bon::Builder, Error)]
#[error("selected producer coordination stopped")]
pub struct RecomputeFailure {
    /// Original catalog, deadline or cumulative admission failure.
    #[source]
    pub cause: Cause<Box<crate::OperationError>>,
    /// Original successful and refused outcomes before the global stop.
    pub completed: Vec<super::RecomputeResult>,
}
