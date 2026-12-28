use precision_wire_model::{NodeVisitor, visit_child};

/// Scoped contextual witness with a borrowed wire projection.
pub(in crate::arbitration) trait ConstraintWitnessWire {
    fn visit_witness(&self, visitor: &mut NodeVisitor<'_>) -> std::ops::ControlFlow<()>;
}

impl<G> ConstraintWitnessWire for precision_types::ScopedTypeComparison<G> {
    fn visit_witness(&self, visitor: &mut NodeVisitor<'_>) -> std::ops::ControlFlow<()> {
        visit_child(&self.wire_view(), visitor)
    }
}

impl<G> ConstraintWitnessWire for precision_types::ScopedIntegerTypeCheck<G> {
    fn visit_witness(&self, visitor: &mut NodeVisitor<'_>) -> std::ops::ControlFlow<()> {
        visit_child(&self.wire_view(), visitor)
    }
}
