use thiserror::Error;

use super::ReservedFillError;
use crate::error::StoreError;

/// Failure of a reserved write: the caller's emitter, the exact-fill check or the engine.
#[derive(Debug, Error)]
pub enum ReserveError<E: std::error::Error + 'static> {
    /// The caller's emitter failed; its own typed error is the source.
    #[error("the reserved value emitter failed")]
    Emitter(#[source] E),
    /// The emitter did not fill the reservation exactly.
    #[error(transparent)]
    Fill(#[from] ReservedFillError),
    /// The engine refused the reservation or the table access.
    #[error(transparent)]
    Store(#[from] StoreError),
}
