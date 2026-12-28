use std::time::Duration;

use crate::constants::DEFAULT_IDLE_INTERVAL;

/// When a checkpoint is made without being asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CheckpointPolicy {
    idle_interval: Duration,
}

impl CheckpointPolicy {
    /// Policy checkpointing after `idle_interval` without change.
    #[must_use]
    pub const fn new(idle_interval: Duration) -> Self {
        Self { idle_interval }
    }

    /// Time without change after which the entries not yet checkpointed are checkpointed.
    #[must_use]
    pub const fn idle_interval(&self) -> Duration {
        self.idle_interval
    }
}

impl Default for CheckpointPolicy {
    fn default() -> Self {
        Self::new(DEFAULT_IDLE_INTERVAL)
    }
}
