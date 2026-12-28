use std::cell::RefCell;
use std::ops::ControlFlow;

use precision_wire_model::{NodeVisitor, WireNode, WireValue};

/// Resumes a callback while the root visitor's stop remains live.
pub struct ResumeCallback<'scope>(pub &'scope RefCell<&'scope mut dyn FnMut()>);

impl std::fmt::Debug for ResumeCallback<'_> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("ResumeCallback")
    }
}

impl WireValue for ResumeCallback<'_> {
    fn visit_root(&self, visitor: &mut NodeVisitor<'_>) -> ControlFlow<()> {
        assert!(visitor(WireNode::Null).is_break());
        (self.0.borrow_mut())();
        ControlFlow::Break(())
    }
}
