use std::ops::ControlFlow;

use precision_wire_model::{
    SourceObjectProvider, SourcePosition, SourceProvider, SourceVisitor, WireText,
};

/// Scoped object with no members or authorized child positions.
#[derive(Debug)]
pub(crate) struct EmptySourceObject;

impl SourceObjectProvider for EmptySourceObject {
    fn visit_member_positions(
        &self,
        _: &mut dyn FnMut(WireText<'_>, SourcePosition) -> ControlFlow<()>,
    ) -> ControlFlow<()> {
        ControlFlow::Continue(())
    }
}

impl SourceProvider for EmptySourceObject {
    fn visit_source_position(
        &self,
        _: SourcePosition,
        _: &mut SourceVisitor<'_>,
    ) -> ControlFlow<()> {
        panic!("an empty object supplies no child position")
    }
}
