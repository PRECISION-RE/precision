use bon::Builder;

use crate::RevisionId;

/// Exact path and regular-blob identity observed in a historical project tree.
#[derive(Debug, Clone, PartialEq, Eq, Builder)]
pub struct HistoricalProjectFile {
    #[builder(into)]
    path: String,
    blob: RevisionId,
}

impl HistoricalProjectFile {
    /// Canonical repository-relative path, including the project directory.
    #[must_use]
    pub fn path(&self) -> &str {
        &self.path
    }

    /// Original blob object identity, independent of the working copy.
    #[must_use]
    pub const fn blob(&self) -> &RevisionId {
        &self.blob
    }
}
