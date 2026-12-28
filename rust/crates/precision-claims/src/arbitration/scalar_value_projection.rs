use precision_wire_model::{
    MemberVisitor, NodeVisitor, WireNode, WireObject, WireText, WireValue, visit_child,
};

/// Borrowed scalar state shared by owned and scoped outcomes.
#[derive(Debug)]
pub(super) enum ScalarValueProjection<'a> {
    Absent,
    Resolved(&'a dyn WireValue),
    Unresolved(&'a dyn WireValue),
}

impl WireValue for ScalarValueProjection<'_> {
    fn visit_root(&self, visitor: &mut NodeVisitor<'_>) -> std::ops::ControlFlow<()> {
        visitor(WireNode::Object(self))
    }
}

impl WireObject for ScalarValueProjection<'_> {
    fn visit_members(&self, visitor: &mut MemberVisitor<'_>) -> std::ops::ControlFlow<()> {
        visitor(
            WireText::Utf8("state"),
            WireNode::Text(WireText::Utf8(self.state())),
        )?;
        self.visit_payload(&mut |name, value| visit_child(value, &mut |node| visitor(name, node)))
    }
    fn visit_represented_members(
        &self,
        visitor: &mut precision_wire_model::RepresentedMemberVisitor<'_>,
    ) -> std::ops::ControlFlow<()> {
        visitor(
            WireText::Utf8("state"),
            &WireNode::Text(WireText::Utf8(self.state())),
        )?;
        self.visit_payload(visitor)
    }
}

impl ScalarValueProjection<'_> {
    fn state(&self) -> &'static str {
        match self {
            Self::Absent => "absent",
            Self::Resolved(_) => "resolved",
            Self::Unresolved(_) => "unresolved",
        }
    }
    fn visit_payload(
        &self,
        visitor: &mut precision_wire_model::RepresentedMemberVisitor<'_>,
    ) -> std::ops::ControlFlow<()> {
        match self {
            Self::Absent => {}
            Self::Resolved(support) => visitor(WireText::Utf8("support"), *support)?,
            Self::Unresolved(candidates) => visitor(WireText::Utf8("candidates"), *candidates)?,
        }
        std::ops::ControlFlow::Continue(())
    }
}
