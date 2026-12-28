use thiserror::Error;

use crate::SourcePosition;

/// Bounded format-representation preparation refusals.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum SourceStagingError {
    /// Raw structure carries no format preparation witness.
    #[error("raw source node has not been prepared")]
    UnpreparedNode,
    /// The source provides no representation preparation entrance.
    #[error("staged source preparation is unavailable")]
    UnavailableRoot,
    /// The provider cannot prepare the authorized occurrence.
    #[error("staged source preparation is unavailable at {position:?}")]
    Unavailable {
        /// Original provider-owned value position.
        position: SourcePosition,
    },
    /// A static marker has no explicit staged model operation.
    #[error("staged model operation is unsupported for {target}")]
    UnsupportedModel {
        /// Exact static Rust model type name.
        target: &'static str,
    },
}
