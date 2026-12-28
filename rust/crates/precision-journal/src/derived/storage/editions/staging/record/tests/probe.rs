use precision_wire_model::{MemberVisitor, NodeVisitor, WireNode, WireObject, WireText, WireValue};
use serde::Serialize;

/// One canonical scalar field shared by reservation failure producers.
#[derive(Debug, Serialize)]
pub(super) struct Probe {
    /// Original scalar emitted during the canonical count and fill.
    pub(super) value: u64,
}

impl WireValue for Probe {
    fn visit_root(&self, visitor: &mut NodeVisitor<'_>) -> std::ops::ControlFlow<()> {
        visitor(WireNode::Object(self))
    }
}

impl WireObject for Probe {
    fn visit_members(&self, visitor: &mut MemberVisitor<'_>) -> std::ops::ControlFlow<()> {
        visitor(WireText::Utf8("value"), WireNode::Unsigned(self.value))
    }
}
