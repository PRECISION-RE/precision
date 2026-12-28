use std::ops::ControlFlow;

use super::witness_checkpoint::WitnessCheckpoint;
use precision_binary_model::{ImageStage, InputIdentity};
use precision_claims::{FactKind, ScopedResolvedFacts};
use precision_wire_model::{NodeVisitor, WireNode, WireSequence, WireValue, visit_child};

/// Borrowed selected facts in resolution order.
#[derive(Debug)]
pub(super) struct EnumerationWitness<'a> {
    pub(super) resolution: &'a ScopedResolvedFacts<'a, 'a, 'a, precision_pass_host::PassContext>,
    pub(super) input: Option<InputIdentity>,
    pub(super) stage: Option<ImageStage>,
    pub(super) kind: FactKind,
    pub(super) checkpoint: &'a WitnessCheckpoint<'a>,
}

impl WireValue for EnumerationWitness<'_> {
    fn visit_root(&self, visitor: &mut NodeVisitor<'_>) -> ControlFlow<()> {
        visitor(WireNode::Sequence(self))
    }
}

impl WireSequence for EnumerationWitness<'_> {
    fn visit_elements(&self, visitor: &mut NodeVisitor<'_>) -> ControlFlow<()> {
        for fact in self.resolution.facts() {
            self.checkpoint.check()?;
            if super::matches_selector(fact.fact(), self.input, self.stage, self.kind) {
                visit_child(&(fact.fact(), fact.value()), visitor)?;
            }
        }
        ControlFlow::Continue(())
    }
}
