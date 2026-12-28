use super::Conflict;
use precision_wire_model::{NodeVisitor, WireValue};

/// Immutable borrowed wire view of a conflict.
#[derive(Debug, Clone, Copy)]
pub struct ConflictView<'a>(&'a Conflict);
impl<'a> ConflictView<'a> {
    pub(super) const fn new(value: &'a Conflict) -> Self {
        Self(value)
    }
}
impl WireValue for ConflictView<'_> {
    fn visit_root(&self, visitor: &mut NodeVisitor<'_>) -> std::ops::ControlFlow<()> {
        WireValue::visit_root(self.0, visitor)
    }
}
