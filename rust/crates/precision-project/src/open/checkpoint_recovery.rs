use precision_journal::Sequence;
use precision_version_control::RevisionId;

/// What recovery did about a checkpoint a crash left half done.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CheckpointRecovery {
    /// No checkpoint was waiting for its commit.
    NothingPending,
    /// The branch had not moved, so the checkpoint never happened; its intent was dropped.
    Abandoned {
        /// The checkpoint.
        number: Sequence,
    },
    /// The branch had moved to the commit of the checkpoint; the flushes were repeated and the checkpoint recorded.
    Completed {
        /// The checkpoint.
        number: Sequence,
        /// The commit.
        commit: RevisionId,
    },
}
