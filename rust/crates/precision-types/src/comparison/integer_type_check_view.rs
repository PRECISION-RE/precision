use super::IntegerTypeCheck;
use precision_wire_model::{NodeVisitor, WireValue};

/// Immutable borrowed wire view of an integer range check.
#[derive(Debug, Clone, Copy)]
pub struct IntegerTypeCheckView<'a>(&'a IntegerTypeCheck);

impl<'a> IntegerTypeCheckView<'a> {
    pub(super) const fn new(value: &'a IntegerTypeCheck) -> Self {
        Self(value)
    }
}

impl WireValue for IntegerTypeCheckView<'_> {
    fn visit_root(&self, visitor: &mut NodeVisitor<'_>) -> std::ops::ControlFlow<()> {
        WireValue::visit_root(self.0, visitor)
    }
}
