use precision_version_control::GitOperation;

use super::RecordedCheckpoint;

/// The checkpoints made by one request, in order, and the git operation that postponed the rest, when one did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckpointRun {
    recorded: Vec<RecordedCheckpoint>,
    postponed: Option<GitOperation>,
}

impl CheckpointRun {
    /// The run of `recorded` checkpoints, stopped by `postponed` when a git operation was in progress.
    pub(crate) const fn new(
        recorded: Vec<RecordedCheckpoint>,
        postponed: Option<GitOperation>,
    ) -> Self {
        Self {
            recorded,
            postponed,
        }
    }

    /// The checkpoints made, in order.
    #[must_use]
    pub fn recorded(&self) -> &[RecordedCheckpoint] {
        &self.recorded
    }

    /// The last checkpoint made, if one was.
    #[must_use]
    pub fn last(&self) -> Option<&RecordedCheckpoint> {
        self.recorded.last()
    }

    /// The git operation in progress that left entries waiting, if one did.
    #[must_use]
    pub const fn postponed(&self) -> Option<GitOperation> {
        self.postponed
    }
}

impl CheckpointRun {
    /// The checkpoints made, in order.
    #[must_use]
    pub fn into_recorded(self) -> Vec<RecordedCheckpoint> {
        self.recorded
    }
}
