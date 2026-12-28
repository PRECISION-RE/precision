use bon::Builder;
use precision_journal::{AppendOutcome, RecoveryReport};

use super::checkpoint_recovery::CheckpointRecovery;
use super::error::{RejectedNote, ReviewEvidenceIssue};
use super::merge_driver_outcome::MergeDriverOutcome;

/// What opening a project did to bring its parts in line.
#[derive(Debug, Clone, Builder)]
pub struct OpenReport {
    created: bool,
    recovery: RecoveryReport,
    checkpoint: CheckpointRecovery,
    import: AppendOutcome,
    rejected: Vec<RejectedNote>,
    review_evidence_issues: Vec<ReviewEvidenceIssue>,
    merge_driver: Option<MergeDriverOutcome>,
}

impl OpenReport {
    /// Whether opening initialised a new project.
    #[must_use]
    pub const fn created(&self) -> bool {
        self.created
    }

    /// What the journal recovery replayed.
    #[must_use]
    pub const fn recovery(&self) -> &RecoveryReport {
        &self.recovery
    }

    /// What was done about a checkpoint left half done.
    #[must_use]
    pub const fn checkpoint(&self) -> &CheckpointRecovery {
        &self.checkpoint
    }

    /// What the registration of the merge driver did, `None` when the opening does not register one.
    #[must_use]
    pub const fn merge_driver(&self) -> Option<&MergeDriverOutcome> {
        self.merge_driver.as_ref()
    }

    /// The entry that imported changes made to the tree outside the project, if there were any.
    #[must_use]
    pub const fn import(&self) -> AppendOutcome {
        self.import
    }

    /// Unavailable evidence for specific reviews. The acknowledgements themselves still import.
    #[must_use]
    pub fn review_evidence_issues(&self) -> &[ReviewEvidenceIssue] {
        &self.review_evidence_issues
    }

    /// The files of the tree that did not import.
    #[must_use]
    pub fn rejected(&self) -> &[RejectedNote] {
        &self.rejected
    }
}
