use serde::Serialize;

use super::comment_entry::CommentEntry;
use crate::provenance::SourceClass;

/// The kept comments of one source class.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, precision_wire_model_derive::WireModel)]
#[wire(view = CommentGroupView)]
pub struct CommentGroup {
    source: SourceClass,
    entries: Vec<CommentEntry>,
}

#[bon::bon]
impl CommentGroup {
    /// Group of `entries` from `source`, which must be sorted by evidence class then claim.
    #[must_use]
    #[builder]
    pub fn new(source: SourceClass, entries: Vec<CommentEntry>) -> Self {
        Self { source, entries }
    }

    /// Source class of the comments.
    #[must_use]
    pub const fn source(&self) -> SourceClass {
        self.source
    }

    /// The comments, strongest evidence first.
    #[must_use]
    pub fn entries(&self) -> &[CommentEntry] {
        &self.entries
    }
}
