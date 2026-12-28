use std::ops::ControlFlow;

use super::witness_checkpoint::WitnessCheckpoint;
use precision_project_format::ProjectManifest;
use precision_wire_model::{NodeVisitor, WireNode, WireSequence, WireValue, visit_child};

/// Borrowed selected requests in manifest order.
#[derive(Debug)]
pub(super) struct SelectionWitness<'a> {
    pub(super) manifest: &'a ProjectManifest,
    pub(super) checkpoint: &'a WitnessCheckpoint<'a>,
}

impl WireValue for SelectionWitness<'_> {
    fn visit_root(&self, visitor: &mut NodeVisitor<'_>) -> ControlFlow<()> {
        visitor(WireNode::Sequence(self))
    }
}

impl WireSequence for SelectionWitness<'_> {
    fn visit_elements(&self, visitor: &mut NodeVisitor<'_>) -> ControlFlow<()> {
        for selected in self.manifest.selected_analysis() {
            self.checkpoint.check()?;
            visit_child(&(selected.namespace, &selected.request), visitor)?;
        }
        ControlFlow::Continue(())
    }
}
