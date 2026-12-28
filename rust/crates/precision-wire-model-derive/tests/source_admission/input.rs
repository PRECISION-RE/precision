use std::cell::Cell;
use std::ops::ControlFlow;

use precision_wire_model::{
    BufferedSourceError, SourceNode, SourceObjectProvider, SourcePosition, SourceProvider,
    SourceSequenceProvider, SourceValue, SourceVisitor, WireText, source_object_root,
    source_sequence_root,
};

#[derive(Debug, bon::Builder)]
pub(super) struct Input {
    #[builder(default)]
    nested: bool,
    #[builder(default)]
    positional: bool,
    #[builder(default)]
    stop: bool,
    #[builder(default)]
    members: Cell<usize>,
}

impl Input {
    pub(super) fn members(&self) -> usize {
        self.members.get()
    }
}

impl SourceValue for Input {
    fn visit_buffered_source_root(
        &self,
        visitor: &mut SourceVisitor<'_>,
    ) -> Result<ControlFlow<()>, BufferedSourceError> {
        Ok(self.visit_source_root(visitor))
    }

    fn visit_source_root(&self, visitor: &mut SourceVisitor<'_>) -> ControlFlow<()> {
        if self.positional {
            source_sequence_root(self, visitor)
        } else {
            source_object_root(self, visitor)
        }
    }
}

impl SourceProvider for Input {
    fn check_buffered_container(&self) -> Result<ControlFlow<()>, BufferedSourceError> {
        Ok(ControlFlow::Continue(()))
    }

    fn visit_buffered_source_position(
        &self,
        position: SourcePosition,
        visitor: &mut SourceVisitor<'_>,
    ) -> Result<ControlFlow<()>, BufferedSourceError> {
        Ok(self.visit_source_position(position, visitor))
    }

    fn visit_source_position(
        &self,
        position: SourcePosition,
        visitor: &mut SourceVisitor<'_>,
    ) -> ControlFlow<()> {
        assert_eq!(position, SourcePosition::new(0));
        if self.nested {
            Input::builder().build().visit_source_root(visitor)
        } else {
            visitor(SourceNode::Boolean(true))
        }
    }
}

impl SourceSequenceProvider for Input {
    fn visit_element_positions(
        &self,
        visitor: &mut dyn FnMut(SourcePosition) -> ControlFlow<()>,
    ) -> ControlFlow<()> {
        self.members.set(self.members.get() + 1);
        if self.stop {
            return ControlFlow::Break(());
        }
        visitor(SourcePosition::new(0))
    }
}

impl SourceObjectProvider for Input {
    fn visit_member_positions(
        &self,
        visitor: &mut dyn FnMut(WireText<'_>, SourcePosition) -> ControlFlow<()>,
    ) -> ControlFlow<()> {
        self.members.set(self.members.get() + 1);
        if self.stop {
            return ControlFlow::Break(());
        }
        visitor(WireText::Utf8("value"), SourcePosition::new(0))
    }
}
