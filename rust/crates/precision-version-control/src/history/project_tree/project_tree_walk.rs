use std::ops::ControlFlow;

use bon::Builder;

use crate::RevisionId;

/// Scoped historical tree identity and whether visitation reached its end.
#[derive(Debug, Clone, PartialEq, Eq, Builder)]
pub struct ProjectTreeWalk {
    root: Option<RevisionId>,
    completion: ControlFlow<()>,
}

impl ProjectTreeWalk {
    /// Project-directory tree identity, absent when that directory does not exist.
    #[must_use]
    pub const fn root(&self) -> Option<&RevisionId> {
        self.root.as_ref()
    }

    /// `Break` when the caller stopped, including on the final visited file.
    pub const fn completion(&self) -> ControlFlow<()> {
        self.completion
    }
}
