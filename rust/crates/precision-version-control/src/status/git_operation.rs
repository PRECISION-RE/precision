use std::fmt;

/// A git operation in progress, which a checkpoint must not write over.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GitOperation {
    /// A merge stopped before it was concluded.
    Merge,
    /// A cherry-pick stopped before it was concluded.
    CherryPick,
    /// A revert stopped before it was concluded.
    Revert,
    /// A rebase stopped before it was concluded.
    Rebase,
    /// A mailbox application stopped before it was concluded.
    ApplyMailbox,
    /// A bisection that has not been concluded.
    Bisect,
    /// Index entries left unmerged without a recorded operation, as after a conflicting stash pop.
    UnmergedEntries,
}

impl fmt::Display for GitOperation {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Merge => "merge",
            Self::CherryPick => "cherry-pick",
            Self::Revert => "revert",
            Self::Rebase => "rebase",
            Self::ApplyMailbox => "mailbox application",
            Self::Bisect => "bisect",
            Self::UnmergedEntries => "unmerged entries",
        })
    }
}
