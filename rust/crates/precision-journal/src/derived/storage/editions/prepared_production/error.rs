use thiserror::Error;

use super::super::production::ProductionBindingError;
use crate::DerivedError;

/// Original resource/emission cause or fixed producing-execution binding refusal.
#[derive(Debug, Error)]
pub(in crate::derived::storage::editions) enum PreparedProductionError {
    /// Original resource or canonical projection/emission cause.
    #[error("immutable production source preparation refused")]
    Source(#[from] DerivedError),
    /// Fixed producing evidence and accepted-revision inconsistency.
    #[error("immutable producing execution binding refused")]
    Binding(#[from] ProductionBindingError),
}
