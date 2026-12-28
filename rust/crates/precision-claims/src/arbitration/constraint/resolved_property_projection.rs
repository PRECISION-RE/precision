use crate::FactKey;
use precision_wire_model::{
    MemberVisitor, NodeVisitor, WireNode, WireObject, WireText, WireValue, visit_child,
};

/// Borrowed property support shared by owned and scoped evidence.
#[derive(Debug)]
pub(in crate::arbitration) struct ResolvedPropertyProjection<'a> {
    pub(in crate::arbitration) fact: FactKey,
    pub(in crate::arbitration) support: &'a dyn WireValue,
}

impl WireValue for ResolvedPropertyProjection<'_> {
    fn visit_root(&self, visitor: &mut NodeVisitor<'_>) -> std::ops::ControlFlow<()> {
        visitor(WireNode::Object(self))
    }
}
impl WireObject for ResolvedPropertyProjection<'_> {
    fn visit_members(&self, visitor: &mut MemberVisitor<'_>) -> std::ops::ControlFlow<()> {
        self.visit_represented_members(&mut |name, value| {
            visit_child(value, &mut |node| visitor(name, node))
        })
    }
    fn visit_represented_members(
        &self,
        visitor: &mut precision_wire_model::RepresentedMemberVisitor<'_>,
    ) -> std::ops::ControlFlow<()> {
        visitor(WireText::Utf8("fact"), &self.fact)?;
        visitor(WireText::Utf8("support"), self.support)
    }
}
