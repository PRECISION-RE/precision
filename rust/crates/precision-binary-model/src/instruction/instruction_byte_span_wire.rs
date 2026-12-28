use std::ops::ControlFlow;

use precision_wire_model::{
    MemberVisitor, NodeVisitor, WireNode, WireObject, WireText, WireValue, visit_child,
};

use super::InstructionByteSpan;

/// Serde serializes the span as its offset and length record.
impl WireValue for InstructionByteSpan {
    fn visit_root(&self, visitor: &mut NodeVisitor<'_>) -> ControlFlow<()> {
        visitor(WireNode::Object(self))
    }
}

impl WireObject for InstructionByteSpan {
    fn visit_members(&self, visitor: &mut MemberVisitor<'_>) -> ControlFlow<()> {
        visit_child(&self.offset(), &mut |node| {
            visitor(WireText::Utf8("offset"), node)
        })?;
        visit_child(&self.length(), &mut |node| {
            visitor(WireText::Utf8("length"), node)
        })
    }
}
