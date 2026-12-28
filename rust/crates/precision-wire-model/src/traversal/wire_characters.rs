use std::fmt::Debug;
use std::ops::ControlFlow;

use super::CharacterVisitor;

/// Immutable decoded Unicode scalars, identical on every traversal.
pub trait WireCharacters: Debug {
    /// Exact UTF-8 byte length of the complete decoded text.
    fn utf8_len(&self) -> usize;

    /// Visits scalars until completion or the callback's first break.
    fn visit_characters(&self, visitor: &mut CharacterVisitor<'_>) -> ControlFlow<()>;
}
