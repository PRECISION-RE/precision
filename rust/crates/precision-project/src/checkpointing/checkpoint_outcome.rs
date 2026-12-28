use precision_version_control::GitOperation;

use super::RecordedCheckpoint;

/// What one checkpoint attempt did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CheckpointOutcome {
    /// The next run of entries became a checkpoint.
    Recorded(RecordedCheckpoint),
    /// A git operation is in progress, so the entries wait in the journal until it concludes.
    Postponed(GitOperation),
    /// No entry waits for a checkpoint.
    NothingPending,
}

impl CheckpointOutcome {
    /// The checkpoint made, if this attempt made one.
    #[must_use]
    pub fn into_recorded(self) -> Option<RecordedCheckpoint> {
        match self {
            Self::Recorded(checkpoint) => Some(checkpoint),
            Self::Postponed(_) | Self::NothingPending => None,
        }
    }
}
