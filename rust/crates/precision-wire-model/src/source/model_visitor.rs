use std::ops::ControlFlow;

use crate::WireValue;

/// Normalized model callback whose borrowed value cannot escape.
pub type ModelVisitor<'visitor> = dyn FnMut(&dyn WireValue) -> ControlFlow<()> + 'visitor;
