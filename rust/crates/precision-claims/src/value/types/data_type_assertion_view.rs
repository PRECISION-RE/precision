use super::DataTypeAssertion;
use precision_wire_model::{NodeVisitor, WireValue};

/// Immutable borrowed wire view of a data assertion.
#[derive(Debug, Clone, Copy)]
pub struct DataTypeAssertionView<'a>(&'a DataTypeAssertion);

impl<'a> DataTypeAssertionView<'a> {
    pub(super) const fn new(value: &'a DataTypeAssertion) -> Self {
        Self(value)
    }
}

impl WireValue for DataTypeAssertionView<'_> {
    fn visit_root(&self, visitor: &mut NodeVisitor<'_>) -> std::ops::ControlFlow<()> {
        WireValue::visit_root(self.0, visitor)
    }
}
