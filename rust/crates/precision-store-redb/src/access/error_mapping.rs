use precision_store::{BackendError, StoreError};

/// Preserves the underlying engine failure as the store's backend source.
pub(crate) fn backend(source: impl std::error::Error + Send + Sync + 'static) -> StoreError {
    StoreError::Backend(BackendError::new(source))
}
