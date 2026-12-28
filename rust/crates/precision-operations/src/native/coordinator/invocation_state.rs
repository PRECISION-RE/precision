use std::sync::Arc;

/// Latest session observation of a selected producer, separate from catalog proof.
#[derive(Debug, Clone)]
pub enum InvocationState {
    /// Actual selected recipe is being reconstructed from registered providers and input.
    Reconstructing,
    /// Admitted invocation has no recorded completion in this session.
    Invoking,
    /// Actual reconstruction or execution refusal.
    Refused {
        /// Original typed operation source shared with its per-item outcome.
        cause: Arc<crate::OperationError>,
    },
    /// Actual atomic publication response, including stale refusal.
    Completed {
        /// Original journal outcome with its complete returned revision.
        outcome: precision_journal::PublicationOutcome,
    },
}
