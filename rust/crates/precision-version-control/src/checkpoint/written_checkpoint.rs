use bon::Builder;

use crate::revision::RevisionId;

/// A checkpoint whose objects are written and flushed but whose reference has not moved yet.
#[derive(Debug, Clone, PartialEq, Eq, Builder)]
pub struct WrittenCheckpoint {
    commit: RevisionId,
    tree: RevisionId,
    parent: Option<RevisionId>,
}

impl WrittenCheckpoint {
    /// The commit.
    #[must_use]
    pub const fn commit(&self) -> &RevisionId {
        &self.commit
    }

    /// The tree of the commit.
    #[must_use]
    pub const fn tree(&self) -> &RevisionId {
        &self.tree
    }

    /// The commit it is built on top of, `None` for the first checkpoint.
    #[must_use]
    pub const fn parent(&self) -> Option<&RevisionId> {
        self.parent.as_ref()
    }
}
