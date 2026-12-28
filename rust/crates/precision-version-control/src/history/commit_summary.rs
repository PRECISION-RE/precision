use bon::Builder;

use crate::identity::CommitIdentity;
use crate::revision::RevisionId;
use crate::trailers::PrecisionTrailers;

/// One commit of the history with the attribution its trailers carry.
#[derive(Debug, Clone, PartialEq, Eq, Builder)]
pub struct CommitSummary {
    id: RevisionId,
    parents: Vec<RevisionId>,
    author: Option<CommitIdentity>,
    #[builder(into)]
    summary: String,
    trailers: PrecisionTrailers,
}

impl CommitSummary {
    /// The commit.
    #[must_use]
    pub const fn id(&self) -> &RevisionId {
        &self.id
    }

    /// Its parents, first parent first.
    #[must_use]
    pub fn parents(&self) -> &[RevisionId] {
        &self.parents
    }

    /// The author, `None` when the commit's author line is not a valid identity.
    #[must_use]
    pub const fn author(&self) -> Option<&CommitIdentity> {
        self.author.as_ref()
    }

    /// First line of the message.
    #[must_use]
    pub fn summary(&self) -> &str {
        &self.summary
    }

    /// The Precision trailers of the message.
    #[must_use]
    pub const fn trailers(&self) -> &PrecisionTrailers {
        &self.trailers
    }
}
