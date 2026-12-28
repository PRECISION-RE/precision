use precision_journal::{JournalRange, Sequence};
use precision_version_control::RevisionId;

/// A checkpoint that is written, flushed, validated and recorded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecordedCheckpoint {
    number: Sequence,
    commit: RevisionId,
    range: JournalRange,
}

#[bon::bon]
impl RecordedCheckpoint {
    #[builder(finish_fn = build)]
    pub(crate) const fn new(number: Sequence, commit: RevisionId, range: JournalRange) -> Self {
        Self {
            number,
            commit,
            range,
        }
    }

    /// Position of the checkpoint in the ledger.
    #[must_use]
    pub const fn number(&self) -> Sequence {
        self.number
    }

    /// The commit.
    #[must_use]
    pub const fn commit(&self) -> &RevisionId {
        &self.commit
    }

    /// The journal entries the checkpoint covers.
    #[must_use]
    pub const fn range(&self) -> JournalRange {
        self.range
    }
}
