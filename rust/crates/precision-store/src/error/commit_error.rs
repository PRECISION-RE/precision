use thiserror::Error;

use super::backend_error::BackendError;

/// Failure of a commit.
///
/// An engine commit failure may have become durable and requires reopening the store.
/// A poisoned entrance or incomplete reservation rolls back before engine commit.
#[derive(Debug, Error)]
pub enum CommitError {
    /// A callback unwound under the transaction entrance; the transaction was rolled back.
    #[error("the writer transaction entrance is poisoned, so the transaction was rolled back")]
    TransactionLockPoisoned,
    /// The engine failed during the commit; the changes of the transaction may nevertheless be durable.
    #[error("the commit failed and the transaction may nevertheless be durable")]
    Backend(#[source] BackendError),
    /// A reserved write did not complete, so the transaction was rolled back and nothing was committed.
    #[error("a reserved write did not complete, so the transaction was rolled back")]
    IncompleteReservation,
}

impl CommitError {
    /// Commit failure caused by the engine error `source`.
    #[must_use]
    pub const fn new(source: BackendError) -> Self {
        Self::Backend(source)
    }
}
