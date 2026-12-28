use thiserror::Error;

use super::ResourceRunError;

/// Prepaid text allocation or trusted completion refusal.
#[derive(Debug, Error)]
pub enum ResourceTextError {
    /// Original admitted capacity cannot fit the native allocation representation.
    #[error("prepaid text capacity cannot be represented")]
    Resource(#[from] ResourceRunError),
    /// The admitted backing allocation could not be created.
    #[error("prepaid text allocation failed")]
    Allocation(#[source] std::collections::TryReserveError),
    /// A different controller attempted to extract the backing allocation.
    #[error("prepaid text belongs to a different resource owner")]
    OwnerMismatch,
}
