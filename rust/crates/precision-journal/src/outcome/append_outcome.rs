use crate::numbering::Sequence;

/// What appending an edit to the journal did.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AppendOutcome {
    /// The edit left every file as it was, so no entry was appended.
    Unchanged,
    /// The entry is durable and its files are in the tree.
    Committed {
        /// Position of the new entry.
        sequence: Sequence,
    },
}

impl AppendOutcome {
    /// The position of the new entry, `None` when nothing changed.
    #[must_use]
    pub const fn sequence(self) -> Option<Sequence> {
        match self {
            Self::Unchanged => None,
            Self::Committed { sequence } => Some(sequence),
        }
    }
}
