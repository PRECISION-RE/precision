use thiserror::Error;

use super::backend_error::BackendError;

/// Failure to open a store.
#[derive(Debug, Error)]
pub enum OpenError {
    /// Another writer holds the store: the typed outcome of the single-writer rule.
    #[error("the store is already open for writing")]
    AlreadyOpen,
    /// The engine below the store failed.
    #[error("the storage engine failed")]
    Backend(#[from] BackendError),
}
