use thiserror::Error;

use crate::SourcePosition;

/// Refusal of authority from another live source scope.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum SourceReplayError {
    /// The occurrence belongs to another scoped container view.
    #[error("source occurrence {position:?} belongs to another scope")]
    ForeignOwner {
        /// Original opaque position from the foreign scope.
        position: SourcePosition,
    },
}
