use std::ops::ControlFlow;

use super::{WireNode, WireText};

/// Member callback whose borrowed name and value cannot escape the invocation.
pub type MemberVisitor<'a> = dyn FnMut(WireText<'_>, WireNode<'_>) -> ControlFlow<()> + 'a;
