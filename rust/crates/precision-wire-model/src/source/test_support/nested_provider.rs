use std::cell::Cell;
use std::ops::ControlFlow;

use crate::{
    BufferedSourceError, SourceObjectProvider, SourcePosition, SourceProvider,
    SourceSequenceProvider, SourceVisitor, WireText,
};

#[derive(Debug, Default)]
pub(crate) struct NestedProvider {
    pub(crate) calls: Cell<usize>,
}

impl SourceProvider for NestedProvider {
    fn check_buffered_container(&self) -> Result<ControlFlow<()>, BufferedSourceError> {
        Ok(ControlFlow::Continue(()))
    }

    fn visit_source_position(
        &self,
        _: SourcePosition,
        visitor: &mut SourceVisitor<'_>,
    ) -> ControlFlow<()> {
        self.calls.set(self.calls.get() + 1);
        crate::source_object_root(self, visitor)
    }

    fn visit_buffered_source_position(
        &self,
        position: SourcePosition,
        visitor: &mut SourceVisitor<'_>,
    ) -> Result<ControlFlow<()>, BufferedSourceError> {
        Ok(self.visit_source_position(position, visitor))
    }
}

impl SourceObjectProvider for NestedProvider {
    fn visit_member_positions(
        &self,
        visitor: &mut dyn FnMut(WireText<'_>, SourcePosition) -> ControlFlow<()>,
    ) -> ControlFlow<()> {
        visitor(WireText::Utf8("nested"), SourcePosition::new(0))
    }
}

impl SourceSequenceProvider for NestedProvider {
    fn visit_element_positions(
        &self,
        visitor: &mut dyn FnMut(SourcePosition) -> ControlFlow<()>,
    ) -> ControlFlow<()> {
        visitor(SourcePosition::new(0))
    }
}
