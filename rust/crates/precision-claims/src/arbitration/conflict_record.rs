use serde::Serialize;

use super::conflict::Conflict;
use super::conflict_status::ConflictStatus;

/// A conflict with its handling status: the form in which surfaces list conflicts.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize)]
pub struct ConflictRecord {
    conflict: Conflict,
    status: ConflictStatus,
}

impl ConflictRecord {
    /// Record of `conflict` as nobody has handled it yet.
    #[must_use]
    pub const fn open(conflict: Conflict) -> Self {
        Self {
            conflict,
            status: ConflictStatus::Open,
        }
    }

    /// The record with another status.
    #[must_use]
    pub fn with_status(self, status: ConflictStatus) -> Self {
        Self { status, ..self }
    }

    /// The conflict.
    #[must_use]
    pub const fn conflict(&self) -> &Conflict {
        &self.conflict
    }

    /// Handling status of the conflict.
    #[must_use]
    pub const fn status(&self) -> ConflictStatus {
        self.status
    }
}
