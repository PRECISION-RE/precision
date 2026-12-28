use precision_wire_model::{NodeVisitor, WireValue};

use super::primary_name::PrimaryName;

/// Immutable borrowed wire view of a primary name.
#[derive(Debug, Clone, Copy)]
pub struct PrimaryNameView<'a>(&'a PrimaryName);

impl<'a> PrimaryNameView<'a> {
    pub(super) const fn new(value: &'a PrimaryName) -> Self {
        Self(value)
    }
}

impl WireValue for PrimaryNameView<'_> {
    fn visit_root(&self, visitor: &mut NodeVisitor<'_>) -> std::ops::ControlFlow<()> {
        WireValue::visit_root(self.0, visitor)
    }
}
