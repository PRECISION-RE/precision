/// Original checked storage refusal or admitted allocation failure.
#[derive(Debug, thiserror::Error)]
pub enum CheckedStorageError<E: std::error::Error + 'static> {
    /// The original admission or checkpoint stopped the operation.
    #[error("storage operation stopped")]
    Stopped(#[source] E),
    /// Allocation failed after the requested backing was admitted.
    #[error("storage backing allocation failed")]
    Allocation(#[source] std::collections::TryReserveError),
    /// The number of retained pieces is not representable.
    #[error("storage piece count overflowed")]
    CountOverflow,
    /// The replay did not reproduce its admitted piece count.
    #[error("storage piece replay changed after admission")]
    InconsistentReplay,
}
