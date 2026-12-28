use thiserror::Error;

use super::{IdentityBoundRefusal, ResourceRunError};

/// Checked per-item admission distinguished from an invalid run declaration.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum ItemBoundError {
    /// The item reached an identity capacity; independent items may continue.
    #[error("{0}")]
    Refused(#[from] IdentityBoundRefusal),
    /// The requested resource cannot be treated as a per-item bound in this run.
    #[error("{0}")]
    Run(#[from] ResourceRunError),
}
