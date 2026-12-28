use std::ops::ControlFlow;

use precision_wire_model::{
    MemberVisitor, RepresentedMemberVisitor, WireNode, WireObject, WireText, WireValue,
};

use crate::IdentityBounds;

impl WireValue for IdentityBounds {
    fn visit_root(
        &self,
        visitor: &mut ::precision_wire_model::NodeVisitor<'_>,
    ) -> ::std::ops::ControlFlow<()> {
        visitor(WireNode::Object(self))
    }
}

impl WireObject for IdentityBounds {
    fn visit_members(&self, visitor: &mut MemberVisitor<'_>) -> ControlFlow<()> {
        for (bound, limit) in self.iter() {
            ::precision_wire_model::visit_child(&limit, &mut |node| {
                visitor(WireText::Utf8(bound.name()), node)
            })?;
        }
        ControlFlow::Continue(())
    }

    fn visit_represented_members(
        &self,
        visitor: &mut RepresentedMemberVisitor<'_>,
    ) -> ControlFlow<()> {
        super::represented_bounds::visit_represented_bounds(self.iter(), visitor)
    }
}
