use std::{cell::Cell, ops::ControlFlow};

use precision_wire_model::{
    SourceNode, SourceObjectProvider, SourcePosition, SourceProvider, SourceSequenceProvider,
    SourceVisitor, WireText,
};

#[derive(Debug, Clone, Copy, Default)]
pub(super) enum Behavior {
    #[default]
    Healthy,
    IgnoresStop,
    EmptyChild,
    UnexplainedStop,
}

#[derive(Debug, Default, bon::Builder)]
pub(super) struct Provider {
    #[builder(default)]
    pub(super) behavior: Behavior,
    #[builder(default)]
    pub(super) productions: Cell<usize>,
    #[builder(default)]
    pub(super) children: Cell<usize>,
}

impl Provider {
    fn emit(&self, visitor: &mut dyn FnMut(SourcePosition) -> ControlFlow<()>) -> ControlFlow<()> {
        self.productions.set(self.productions.get() + 1);
        if matches!(self.behavior, Behavior::UnexplainedStop) {
            return ControlFlow::Break(());
        }
        for index in 0..3 {
            let flow = visitor(SourcePosition::new(index));
            if flow.is_break() && !matches!(self.behavior, Behavior::IgnoresStop) {
                return flow;
            }
        }
        ControlFlow::Continue(())
    }
}

impl SourceProvider for Provider {
    fn visit_source_position(
        &self,
        _: SourcePosition,
        visitor: &mut SourceVisitor<'_>,
    ) -> ControlFlow<()> {
        self.children.set(self.children.get() + 1);
        if matches!(self.behavior, Behavior::EmptyChild) {
            ControlFlow::Continue(())
        } else {
            visitor(SourceNode::Null)
        }
    }
}

impl SourceObjectProvider for Provider {
    fn visit_member_positions(
        &self,
        visitor: &mut dyn FnMut(WireText<'_>, SourcePosition) -> ControlFlow<()>,
    ) -> ControlFlow<()> {
        self.emit(&mut |position| {
            let name = if position.value() == 0 {
                "other"
            } else {
                "field"
            };
            visitor(WireText::Utf8(name), position)
        })
    }
}

impl SourceSequenceProvider for Provider {
    fn visit_element_positions(
        &self,
        visitor: &mut dyn FnMut(SourcePosition) -> ControlFlow<()>,
    ) -> ControlFlow<()> {
        self.emit(visitor)
    }
}
