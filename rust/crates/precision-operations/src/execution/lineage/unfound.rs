use precision_journal::Sequence;

use super::hold::Hold;
use crate::OperationError;

/// Why a call that names no entry finds none that its caller may revert.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Unfound {
    /// No edit is a candidate.
    Absent,
    /// No candidate is an edit of the caller.
    NoneOwned,
    /// The latest candidate of the caller is the edit `sequence`, and `hold` keeps it.
    Held { sequence: Sequence, hold: Hold },
}

impl Unfound {
    /// The refusal of an undo.
    pub(super) fn of_undo(self) -> OperationError {
        match self {
            Self::Absent => OperationError::NothingToUndo,
            Self::NoneOwned => OperationError::NoOwnedEditToUndo,
            Self::Held {
                sequence,
                hold: Hold::Revert { revert, author },
            } => OperationError::OwnEditNotUndoable {
                sequence,
                revert,
                author,
            },
            Self::Held { sequence, hold } => hold.named(sequence),
        }
    }

    /// The refusal of a redo.
    pub(super) fn of_redo(self) -> OperationError {
        match self {
            Self::Absent => OperationError::NothingToRedo,
            Self::NoneOwned => OperationError::NoOwnedUndoToRedo,
            Self::Held {
                sequence,
                hold: Hold::Revert { revert, author },
            } => OperationError::OwnUndoNotRedoable {
                sequence,
                revert,
                author,
            },
            Self::Held { sequence, hold } => hold.named(sequence),
        }
    }
}
