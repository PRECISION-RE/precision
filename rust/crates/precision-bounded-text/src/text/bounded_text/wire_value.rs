use precision_wire_model::{WireNode, WireText, WireValue};

use super::{BoundedText, TextKind};

impl<K: TextKind> WireValue for BoundedText<K> {
    fn visit_root(
        &self,
        visitor: &mut ::precision_wire_model::NodeVisitor<'_>,
    ) -> ::std::ops::ControlFlow<()> {
        visitor(WireNode::Text(WireText::Utf8(self.as_str())))
    }
}
