/// Original checked integer refusal or admitted allocation failure.
#[derive(Debug, thiserror::Error)]
pub enum CheckedIntegerError<E: std::error::Error + 'static> {
    /// The original admission or checkpoint stopped the operation.
    #[error("integer operation stopped")]
    Stopped(#[source] E),
    /// Allocation failed after the requested backing was admitted.
    #[error("integer backing allocation failed")]
    Allocation(#[source] std::collections::TryReserveError),
    /// Canonical validation rejected the encoded bytes.
    #[error("integer encoding is not canonical")]
    Invalid(#[source] super::IntegerValueParseError),
}
