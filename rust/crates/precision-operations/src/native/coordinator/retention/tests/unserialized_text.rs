use std::ops::ControlFlow;

use precision_wire_model::{NodeVisitor, WireValue};

/// Borrowed listing input with no Serde serialization capability.
#[derive(Debug)]
pub(super) struct UnserializedText<'text>(pub(super) &'text str);

impl WireValue for UnserializedText<'_> {
    fn visit_root(&self, visitor: &mut NodeVisitor<'_>) -> ControlFlow<()> {
        self.0.visit_root(visitor)
    }
}
