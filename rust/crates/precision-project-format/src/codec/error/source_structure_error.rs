use thiserror::Error;

use crate::codec::SourceKind;

/// Internal source delivery disagrees with completed grammar state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum SourceStructureError {
    /// Completed traversal delivered no root token.
    #[error("completed source traversal delivered no root at byte {offset}")]
    MissingRoot {
        /// Completed root's source start.
        offset: usize,
    },
    /// A value cursor received a delimiter token.
    #[error("source value delivery found {found:?} at byte {offset}")]
    NonValueToken {
        /// Exact delivered token start.
        offset: usize,
        /// Actual token category without token ownership.
        found: SourceKind,
    },
    /// An object value arrived without its preceding member name.
    #[error("source member delivery has no name for the value at byte {offset}")]
    MissingMemberName {
        /// Exact unnamed value start.
        offset: usize,
    },
}
