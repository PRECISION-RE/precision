use serde::{Deserialize, Serialize};

use crate::numbering::Sequence;

/// A run of journal entries, both ends included.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct JournalRange {
    first: Sequence,
    last: Sequence,
}

#[bon::bon]
impl JournalRange {
    /// The entries from `first` to `last`.
    #[must_use]
    #[builder(const)]
    pub const fn new(first: Sequence, last: Sequence) -> Self {
        Self { first, last }
    }

    /// First entry of the run.
    #[must_use]
    pub const fn first(&self) -> Sequence {
        self.first
    }

    /// Last entry of the run.
    #[must_use]
    pub const fn last(&self) -> Sequence {
        self.last
    }
}
