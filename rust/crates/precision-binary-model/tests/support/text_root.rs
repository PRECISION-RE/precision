//! A format root holding one text spelling, as a direct or an acquired entrance delivers it.

use std::ops::ControlFlow;

use precision_wire_model::{BufferedSourceError, SourceNode, SourceValue, SourceVisitor, WireText};

#[derive(Debug)]
pub(crate) struct TextRoot(pub(crate) String);

impl SourceValue for TextRoot {
    fn visit_source_root(&self, visitor: &mut SourceVisitor<'_>) -> ControlFlow<()> {
        visitor(SourceNode::Text(WireText::Utf8(&self.0)))
    }

    fn visit_buffered_source_root(
        &self,
        visitor: &mut SourceVisitor<'_>,
    ) -> Result<ControlFlow<()>, BufferedSourceError> {
        Ok(visitor(SourceNode::Text(WireText::Utf8(&self.0))))
    }
}
