use precision_bounded_text::{BoundedText, TextKind, TextShape};

use crate::constants::MAX_REVISION_NAME_BYTES;

/// Kind of bounded text held by a revision name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RevisionKind {}

impl TextKind for RevisionKind {
    const LABEL: &'static str = "revision name";
    const MAX_BYTES: usize = MAX_REVISION_NAME_BYTES;
    const SHAPE: TextShape = TextShape::SingleLine;
}

/// Name of a revision of the project as the version-control layer spells it, such as a commit identifier.
///
/// The journal records the name an entry was made on and never interprets it.
pub type RevisionName = BoundedText<RevisionKind>;
