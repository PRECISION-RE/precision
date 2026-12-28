use std::ops::ControlFlow;

use precision_wire_model::{NodeVisitor, WireNode, WireValue};

use super::InstructionLength;

/// Serde serializes the length as its byte count.
impl WireValue for InstructionLength {
    fn visit_root(&self, visitor: &mut NodeVisitor<'_>) -> ControlFlow<()> {
        visitor(WireNode::Unsigned(u64::from(self.get())))
    }
}
