use thiserror::Error;

use super::backend_error::BackendError;

/// Failure of an operation on an open store.
#[derive(Debug, Error)]
pub enum StoreError {
    /// Another call holds the writer transaction entrance.
    #[error("the writer transaction is busy")]
    Busy,
    /// A callback unwound while holding the writer transaction entrance.
    #[error("the writer transaction entrance is poisoned")]
    TransactionLockPoisoned,
    /// A requested table identity is invalid.
    #[error("the table identity is invalid")]
    Identity(#[from] crate::TableNameError),
    /// A commit failed earlier: its changes may be durable, so the store refuses writes until it is opened again.
    #[error(
        "a commit failed and its outcome is unknown: reopen the store to learn what became durable"
    )]
    ReopenRequired,
    /// The engine below the store failed.
    #[error("the storage engine failed")]
    Backend(#[from] BackendError),
}
