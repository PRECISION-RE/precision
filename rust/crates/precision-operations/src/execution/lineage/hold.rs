use precision_binary_model::InputIdentity;
use precision_journal::Sequence;

use crate::{OperationError, RevertAuthor};

/// What keeps a caller from reverting an edit of its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Hold {
    /// The latest undo or redo of the edit is not the caller's.
    Revert {
        revert: Sequence,
        author: RevertAuthor,
    },
    /// Claims of others stand on an input that the revert would remove.
    Input { input: InputIdentity, claims: usize },
}

impl Hold {
    /// The refusal of a call that names the edit `sequence`.
    pub(super) fn named(self, sequence: Sequence) -> OperationError {
        match self {
            Self::Revert { revert, author } => OperationError::RevertNotOwned {
                sequence,
                revert,
                author,
            },
            Self::Input { input, claims } => OperationError::InputInUse {
                sequence,
                input,
                claims,
            },
        }
    }
}
