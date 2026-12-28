use precision_bounded_text::{BoundedText, TextKind, TextShape};

use super::constants::MAX_COMMENT_BYTES;

/// Kind of bounded text held by a comment.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CommentKind {}

impl TextKind for CommentKind {
    const LABEL: &'static str = "comment";
    const MAX_BYTES: usize = MAX_COMMENT_BYTES;
    const SHAPE: TextShape = TextShape::MultiLine;
}

/// Comment on a program element, on several lines and bounded in length.
pub type CommentText = BoundedText<CommentKind>;
