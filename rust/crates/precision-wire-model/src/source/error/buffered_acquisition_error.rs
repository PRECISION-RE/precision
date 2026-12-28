use thiserror::Error;

use crate::SourcePosition;

/// Bounded acquisition and capability causes independent of projection transport.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum BufferedAcquisitionError {
    /// A raw structural node has no acquisition provider or witness.
    #[error("raw source node has not been acquired")]
    UnacquiredNode,
    /// The provider has no staged container-entry capability.
    #[error("buffered container entry is unavailable")]
    UnavailableContainer,
    /// A source value provides no buffered root entrance.
    #[error("buffered root acquisition is unavailable")]
    UnavailableRoot,
    /// A marker selected buffered input without an explicit acquired-model operation.
    #[error("acquired model operation is unsupported for {target}")]
    UnsupportedModel {
        /// Exact static Rust model type name.
        target: &'static str,
    },
    /// The provider has no audited buffered acquisition path.
    #[error("buffered acquisition is unavailable at {position:?}")]
    Unavailable {
        /// Original provider-owned value position.
        position: SourcePosition,
    },
    /// The checked transport retained the original acquisition failure.
    #[error("buffered source acquisition stopped at {position:?}")]
    AcquisitionStopped {
        /// Original provider-owned subtree position.
        position: SourcePosition,
    },
}
