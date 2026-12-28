use precision_wire_model::{NodeVisitor, WireNode, WireSequence, WireValue};

use super::constraint_witness_wire::ConstraintWitnessWire;

/// Borrowed ordered witnesses while their original guards remain live.
pub(in crate::arbitration) struct ScopedConstraintWitnessSequence<'a, W> {
    pub(in crate::arbitration) witnesses: &'a [W],
}

impl<W> std::fmt::Debug for ScopedConstraintWitnessSequence<'_, W> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ScopedConstraintWitnessSequence")
            .finish_non_exhaustive()
    }
}
impl<W: ConstraintWitnessWire> WireValue for ScopedConstraintWitnessSequence<'_, W> {
    fn visit_root(&self, visitor: &mut NodeVisitor<'_>) -> std::ops::ControlFlow<()> {
        visitor(WireNode::Sequence(self))
    }
}
impl<W: ConstraintWitnessWire> WireSequence for ScopedConstraintWitnessSequence<'_, W> {
    fn visit_elements(&self, visitor: &mut NodeVisitor<'_>) -> std::ops::ControlFlow<()> {
        for witness in self.witnesses {
            witness.visit_witness(visitor)?;
        }
        std::ops::ControlFlow::Continue(())
    }
}
