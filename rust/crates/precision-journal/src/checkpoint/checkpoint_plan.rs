use precision_attribution::TrackedAttribution;

use super::journal_range::JournalRange;

/// The entries the next checkpoint covers: a run that never mixes two attribution tuples.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckpointPlan {
    range: JournalRange,
    attribution: TrackedAttribution,
}

impl CheckpointPlan {
    pub(crate) const fn new(range: JournalRange, attribution: TrackedAttribution) -> Self {
        Self { range, attribution }
    }

    /// The entries the checkpoint covers.
    #[must_use]
    pub const fn range(&self) -> JournalRange {
        self.range
    }

    /// The one attribution every covered entry carries.
    #[must_use]
    pub const fn attribution(&self) -> &TrackedAttribution {
        &self.attribution
    }
}
