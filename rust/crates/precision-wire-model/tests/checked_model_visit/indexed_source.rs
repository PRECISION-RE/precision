use std::ops::ControlFlow;

use precision_wire_model::{
    SourceNode, SourcePosition, SourceProvider, SourceSequenceProvider, SourceVisitor,
};

#[derive(Debug)]
pub(super) struct IndexedSource;

impl SourceProvider for IndexedSource {
    fn visit_source_position(
        &self,
        _: SourcePosition,
        visitor: &mut SourceVisitor<'_>,
    ) -> ControlFlow<()> {
        visitor(SourceNode::Number("7"))
    }
}

impl SourceSequenceProvider for IndexedSource {
    fn visit_element_positions(
        &self,
        visitor: &mut dyn FnMut(SourcePosition) -> ControlFlow<()>,
    ) -> ControlFlow<()> {
        visitor(SourcePosition::new(0))?;
        visitor(SourcePosition::new(1))
    }
}
