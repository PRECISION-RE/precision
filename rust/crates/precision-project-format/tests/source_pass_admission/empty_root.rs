use std::ops::ControlFlow;

use precision_wire_model::{NodeVisitor, WireValue};

#[derive(Debug)]
pub(super) struct EmptyRoot;

impl WireValue for EmptyRoot {
    fn visit_root(&self, _: &mut NodeVisitor<'_>) -> ControlFlow<()> {
        ControlFlow::Continue(())
    }
}
