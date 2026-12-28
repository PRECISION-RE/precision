use precision_wire_model::{
    MemberVisitor, NodeVisitor, WireNode, WireObject, WireText, WireValue, visit_child,
};

/// Borrowed set contents shared by owned and scoped outcomes.
#[derive(Debug)]
pub(super) struct SetValueProjection<'a> {
    pub(super) entries: &'a dyn WireValue,
    pub(super) closed_by: &'a dyn WireValue,
}

impl WireValue for SetValueProjection<'_> {
    fn visit_root(&self, visitor: &mut NodeVisitor<'_>) -> std::ops::ControlFlow<()> {
        visitor(WireNode::Object(self))
    }
}

impl WireObject for SetValueProjection<'_> {
    fn visit_members(&self, visitor: &mut MemberVisitor<'_>) -> std::ops::ControlFlow<()> {
        self.visit_represented_members(&mut |name, value| {
            visit_child(value, &mut |node| visitor(name, node))
        })
    }
    fn visit_represented_members(
        &self,
        visitor: &mut precision_wire_model::RepresentedMemberVisitor<'_>,
    ) -> std::ops::ControlFlow<()> {
        visitor(WireText::Utf8("entries"), self.entries)?;
        visitor(WireText::Utf8("closed_by"), self.closed_by)
    }
}
