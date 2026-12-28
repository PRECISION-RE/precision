use precision_wire_model::{
    MemberVisitor, NodeVisitor, WireNode, WireObject, WireText, WireValue, visit_child,
};

/// Borrowed set membership shared by owned and scoped outcomes.
#[derive(Debug)]
pub(super) struct SetMemberProjection<'a> {
    pub(super) member: &'a dyn WireValue,
    pub(super) membership: &'a dyn WireValue,
}

impl WireValue for SetMemberProjection<'_> {
    fn visit_root(&self, visitor: &mut NodeVisitor<'_>) -> std::ops::ControlFlow<()> {
        visitor(WireNode::Object(self))
    }
}

impl WireObject for SetMemberProjection<'_> {
    fn visit_members(&self, visitor: &mut MemberVisitor<'_>) -> std::ops::ControlFlow<()> {
        self.visit_represented_members(&mut |name, value| {
            visit_child(value, &mut |node| visitor(name, node))
        })
    }
    fn visit_represented_members(
        &self,
        visitor: &mut precision_wire_model::RepresentedMemberVisitor<'_>,
    ) -> std::ops::ControlFlow<()> {
        visitor(WireText::Utf8("member"), self.member)?;
        visitor(WireText::Utf8("membership"), self.membership)
    }
}
