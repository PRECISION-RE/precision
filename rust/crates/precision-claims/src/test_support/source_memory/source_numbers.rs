use std::ops::ControlFlow;

use precision_wire_model::{
    SourceNode, SourcePosition, SourceProvider, SourceSequenceProvider, SourceVisitor,
};

/// Immutable numeric spellings for scoped model-source tests.
#[derive(Debug)]
pub(crate) struct SourceNumbers<'value>(pub(crate) &'value [&'value str]);

impl SourceProvider for SourceNumbers<'_> {
    fn visit_source_position(
        &self,
        position: SourcePosition,
        visitor: &mut SourceVisitor<'_>,
    ) -> ControlFlow<()> {
        visitor(SourceNode::Number(self.0[position.value()]))
    }
}

impl SourceSequenceProvider for SourceNumbers<'_> {
    fn visit_element_positions(
        &self,
        visitor: &mut dyn FnMut(SourcePosition) -> ControlFlow<()>,
    ) -> ControlFlow<()> {
        for position in 0..self.0.len() {
            visitor(SourcePosition::new(position))?;
        }
        ControlFlow::Continue(())
    }
}
