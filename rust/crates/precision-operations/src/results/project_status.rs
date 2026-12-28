use bon::Builder;
use precision_attribution::TrackingLevel;
use precision_binary_model::InputIdentity;
use precision_journal::Sequence;
use precision_version_control::{GitOperation, RevisionId};

/// The state of the project as a whole.
///
/// Built with [`ProjectStatus::builder`].
#[derive(Debug, Clone, PartialEq, Eq, Builder)]
pub struct ProjectStatus {
    tracking_level: TrackingLevel,
    versioning_enabled: bool,
    journal_sequence: Option<Sequence>,
    branch_tip: Option<RevisionId>,
    checkpoint_pending: bool,
    inputs: Vec<InputIdentity>,
    git_operation: Option<GitOperation>,
}

impl ProjectStatus {
    /// How much of the attribution record of a change is kept.
    #[must_use]
    pub const fn tracking_level(&self) -> TrackingLevel {
        self.tracking_level
    }

    /// Whether the project is versioned.
    #[must_use]
    pub const fn versioning_enabled(&self) -> bool {
        self.versioning_enabled
    }

    /// The last entry of the journal, `None` while the journal is empty.
    #[must_use]
    pub const fn journal_sequence(&self) -> Option<Sequence> {
        self.journal_sequence
    }

    /// The commit the branch points at, `None` before the first commit.
    #[must_use]
    pub const fn branch_tip(&self) -> Option<&RevisionId> {
        self.branch_tip.as_ref()
    }

    /// Whether changes wait for a checkpoint.
    #[must_use]
    pub const fn checkpoint_pending(&self) -> bool {
        self.checkpoint_pending
    }

    /// The inputs the project analyses.
    #[must_use]
    pub fn inputs(&self) -> &[InputIdentity] {
        &self.inputs
    }

    /// The git operation in progress in the repository, `None` when none is.
    #[must_use]
    pub const fn git_operation(&self) -> Option<GitOperation> {
        self.git_operation
    }
}
