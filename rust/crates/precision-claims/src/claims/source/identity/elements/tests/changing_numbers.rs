use std::{cell::Cell, ops::ControlFlow};

use precision_wire_model::{SourcePosition, SourceProvider, SourceSequenceProvider, SourceVisitor};

use crate::test_support::SourceNumbers;

#[derive(Debug)]
pub(super) struct ChangingNumbers {
    pub(super) replay_length: usize,
    pub(super) visits: Cell<usize>,
}

impl SourceProvider for ChangingNumbers {
    fn visit_source_position(
        &self,
        position: SourcePosition,
        visitor: &mut SourceVisitor<'_>,
    ) -> ControlFlow<()> {
        SourceNumbers(&["1", "2", "3"]).visit_source_position(position, visitor)
    }
}

impl SourceSequenceProvider for ChangingNumbers {
    fn visit_element_positions(
        &self,
        visitor: &mut dyn FnMut(SourcePosition) -> ControlFlow<()>,
    ) -> ControlFlow<()> {
        let visit = self.visits.get();
        self.visits.set(visit + 1);
        let length = if visit == 0 { 2 } else { self.replay_length };
        for position in 0..length {
            visitor(SourcePosition::new(position))?;
        }
        ControlFlow::Continue(())
    }
}
