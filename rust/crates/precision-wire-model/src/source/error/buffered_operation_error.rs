use thiserror::Error;

/// Typed model operation unavailable through the buffered decoder contract.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum BufferedOperationError {
    /// Original source projection protocol failure.
    #[error("buffered integer source projection failed")]
    Projection(#[source] crate::ProjectionError),
    /// Ordinary intermediate-value decoding has no native128 integer operation.
    #[error("buffered integer operation is unsupported for {target}")]
    UnsupportedInteger {
        /// Exact static Rust integer type name.
        target: &'static str,
    },
}
