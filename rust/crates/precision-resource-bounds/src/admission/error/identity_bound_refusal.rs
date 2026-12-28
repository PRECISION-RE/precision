use thiserror::Error;

use crate::ResourceBoundError;

/// Per-item refusal admitted only for a resource declared in content identity.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
#[error("{cause}")]
pub struct IdentityBoundRefusal {
    #[source]
    cause: ResourceBoundError,
}

impl IdentityBoundRefusal {
    pub(in crate::admission) const fn new(cause: ResourceBoundError) -> Self {
        Self { cause }
    }

    /// Original resource, configured capacity and attempted usage.
    #[must_use]
    pub const fn cause(&self) -> &ResourceBoundError {
        &self.cause
    }
}
