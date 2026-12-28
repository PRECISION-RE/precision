use std::cell::Cell;
use std::ops::ControlFlow;

use precision_wire_model::{
    BufferedSourceError, ProjectionError, SourceNode, SourceObjectProvider, SourcePosition,
    SourceProvider, SourceSequenceProvider, SourceValue, SourceVisitor, WireText,
    source_object_root, source_sequence_root,
};

#[derive(Debug, bon::Builder)]
pub(super) struct Input {
    positional: bool,
    #[builder(default)]
    payload: bool,
    #[builder(default)]
    metadata: Cell<usize>,
    #[builder(default)]
    members: Cell<usize>,
    #[builder(default)]
    replays: Cell<usize>,
}

impl Input {
    pub(super) fn effects(&self) -> (usize, usize, usize) {
        (self.metadata.get(), self.members.get(), self.replays.get())
    }
}

impl SourceValue for Input {
    fn visit_source_root(&self, visitor: &mut SourceVisitor<'_>) -> ControlFlow<()> {
        if self.positional {
            source_sequence_root(self, visitor)
        } else {
            source_object_root(self, visitor)
        }
    }

    fn visit_staged_source_root(
        &self,
        visitor: &mut SourceVisitor<'_>,
    ) -> Result<ControlFlow<()>, ProjectionError> {
        Ok(self.visit_source_root(visitor))
    }

    fn visit_buffered_source_root(
        &self,
        visitor: &mut SourceVisitor<'_>,
    ) -> Result<ControlFlow<()>, BufferedSourceError> {
        Ok(self.visit_source_root(visitor))
    }
}

impl SourceProvider for Input {
    fn check_buffered_container(&self) -> Result<ControlFlow<()>, BufferedSourceError> {
        self.metadata.set(self.metadata.get() + 1);
        Ok(ControlFlow::Continue(()))
    }

    fn visit_source_position(
        &self,
        position: SourcePosition,
        visitor: &mut SourceVisitor<'_>,
    ) -> ControlFlow<()> {
        self.replays.set(self.replays.get() + 1);
        if position == SourcePosition::new(0) {
            visitor(SourceNode::Text(WireText::Utf8(if self.payload {
                "Data"
            } else {
                "Ready"
            })))
        } else {
            assert!(self.payload);
            assert_eq!(position, SourcePosition::new(1));
            visitor(SourceNode::Boolean(true))
        }
    }

    fn visit_buffered_source_position(
        &self,
        position: SourcePosition,
        visitor: &mut SourceVisitor<'_>,
    ) -> Result<ControlFlow<()>, BufferedSourceError> {
        Ok(self.visit_source_position(position, visitor))
    }
}

impl SourceObjectProvider for Input {
    fn visit_member_positions(
        &self,
        visitor: &mut dyn FnMut(WireText<'_>, SourcePosition) -> ControlFlow<()>,
    ) -> ControlFlow<()> {
        self.members.set(self.members.get() + 1);
        if self.payload {
            visitor(WireText::Utf8("value"), SourcePosition::new(1))?;
        }
        visitor(WireText::Utf8("kind"), SourcePosition::new(0))
    }
}

impl SourceSequenceProvider for Input {
    fn visit_element_positions(
        &self,
        visitor: &mut dyn FnMut(SourcePosition) -> ControlFlow<()>,
    ) -> ControlFlow<()> {
        self.members.set(self.members.get() + 1);
        visitor(SourcePosition::new(0))?;
        if self.payload {
            visitor(SourcePosition::new(1))
        } else {
            ControlFlow::Continue(())
        }
    }
}
