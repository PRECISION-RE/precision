use bon::Builder;
use precision_attribution::TrackedAttribution;
use serde::{Deserialize, Serialize};

use super::checkpoint_state::CheckpointState;
use super::journal_range::JournalRange;
use crate::numbering::Sequence;
use crate::revision::RevisionName;

/// The durable record of a checkpoint: its intent first, then the commit once it exists.
#[derive(Debug, Clone, PartialEq, Eq, Builder, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CheckpointRecord {
    number: Sequence,
    state: CheckpointState,
    range: JournalRange,
    attribution: TrackedAttribution,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    parent: Option<RevisionName>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    commit: Option<RevisionName>,
}

impl CheckpointRecord {
    /// Position of the checkpoint in the ledger.
    #[must_use]
    pub const fn number(&self) -> Sequence {
        self.number
    }

    /// How far the checkpoint has come.
    #[must_use]
    pub const fn state(&self) -> CheckpointState {
        self.state
    }

    /// The journal entries the checkpoint covers.
    #[must_use]
    pub const fn range(&self) -> JournalRange {
        self.range
    }

    /// The one attribution the checkpoint carries.
    #[must_use]
    pub const fn attribution(&self) -> &TrackedAttribution {
        &self.attribution
    }

    /// Revision the checkpoint was built on top of, `None` for the first.
    #[must_use]
    pub const fn parent(&self) -> Option<&RevisionName> {
        self.parent.as_ref()
    }

    /// The commit, once the checkpoint is recorded.
    #[must_use]
    pub const fn commit(&self) -> Option<&RevisionName> {
        self.commit.as_ref()
    }

    pub(crate) fn recorded(self, commit: RevisionName) -> Self {
        Self {
            state: CheckpointState::Recorded,
            commit: Some(commit),
            ..self
        }
    }
}
