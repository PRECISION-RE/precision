use std::collections::TryReserveError;

/// Original stop or allocation failure while copying a canonical function body.
#[derive(Debug, thiserror::Error)]
pub(crate) enum ScopedFunctionBodyError<E: std::error::Error + 'static> {
    /// The original account or checkpoint refused the copy.
    #[error("function body copy was stopped")]
    Stopped(#[source] E),
    /// Allocation failed after the backing storage was admitted.
    #[error("function body copy could not allocate its admitted storage")]
    Allocation(#[source] TryReserveError),
}
