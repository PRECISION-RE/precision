use precision_wire_model::{
    MemberVisitor, NodeVisitor, WireNode, WireObject, WireText, WireValue, visit_child,
};

use crate::ClaimId;

/// Borrowed value support shared by owned and scoped results.
#[derive(Debug)]
pub(super) struct ValueSupportProjection<'a> {
    pub(super) value: &'a dyn WireValue,
    pub(super) claims: &'a Vec<ClaimId>,
}

impl WireValue for ValueSupportProjection<'_> {
    fn visit_root(&self, visitor: &mut NodeVisitor<'_>) -> std::ops::ControlFlow<()> {
        visitor(WireNode::Object(self))
    }
}

impl WireObject for ValueSupportProjection<'_> {
    fn visit_members(&self, visitor: &mut MemberVisitor<'_>) -> std::ops::ControlFlow<()> {
        self.visit_represented_members(&mut |name, value| {
            visit_child(value, &mut |node| visitor(name, node))
        })
    }
    fn visit_represented_members(
        &self,
        visitor: &mut precision_wire_model::RepresentedMemberVisitor<'_>,
    ) -> std::ops::ControlFlow<()> {
        visitor(WireText::Utf8("value"), self.value)?;
        visitor(WireText::Utf8("claims"), self.claims)
    }
}
