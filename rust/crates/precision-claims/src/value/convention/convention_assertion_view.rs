use super::ConventionAssertion;

/// Immutable borrowed wire view of a convention assertion.
#[derive(Debug, Clone, Copy)]
pub struct ConventionAssertionView<'a>(&'a ConventionAssertion);

impl<'a> ConventionAssertionView<'a> {
    pub(super) const fn new(value: &'a ConventionAssertion) -> Self {
        Self(value)
    }
}

impl precision_wire_model::WireValue for ConventionAssertionView<'_> {
    fn visit_root(
        &self,
        visitor: &mut precision_wire_model::NodeVisitor<'_>,
    ) -> std::ops::ControlFlow<()> {
        precision_wire_model::WireValue::visit_root(self.0, visitor)
    }
}
