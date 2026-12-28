use bon::Builder;
use precision_attribution::TrackedAttribution;

use super::checkpoint_file::CheckpointFile;
use super::journal_span::JournalSpan;
use crate::identity::CommitIdentity;
use crate::revision::RevisionId;

/// Checkpoint content, attribution, journal span and optional fully evaluated revision.
///
/// The committed project tree comes only from `files`, independently of later working-tree entries.
/// An explicit identity overrides the configured repository identity.
#[derive(Debug, Clone, PartialEq, Eq, Builder)]
pub struct CheckpointRequest {
    attribution: TrackedAttribution,
    span: JournalSpan,
    #[builder(into)]
    format: String,
    #[builder(into)]
    summary: String,
    identity: Option<CommitIdentity>,
    evaluated_revision: Option<RevisionId>,
    files: Vec<CheckpointFile>,
}

impl CheckpointRequest {
    /// Revision whose reachable merges were completely evaluated; absence certifies no history.
    #[must_use]
    pub const fn evaluated_revision(&self) -> Option<&RevisionId> {
        self.evaluated_revision.as_ref()
    }

    /// The one attribution tuple every covered entry carries.
    #[must_use]
    pub const fn attribution(&self) -> &TrackedAttribution {
        &self.attribution
    }

    /// The journal entries the checkpoint covers.
    #[must_use]
    pub const fn span(&self) -> JournalSpan {
        self.span
    }

    /// Version of the project format, written in the `Precision-Format` trailer.
    #[must_use]
    pub fn format(&self) -> &str {
        &self.format
    }

    /// First line of the commit message.
    #[must_use]
    pub fn summary(&self) -> &str {
        &self.summary
    }

    /// The files of the project tree the commit holds.
    #[must_use]
    pub fn files(&self) -> &[CheckpointFile] {
        &self.files
    }

    /// Identity the commit is made under, when the caller chooses it.
    #[must_use]
    pub const fn identity(&self) -> Option<&CommitIdentity> {
        self.identity.as_ref()
    }
}
