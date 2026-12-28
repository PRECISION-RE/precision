use std::ops::ControlFlow;

use super::SourceNode;

/// Source callback whose borrowed nodes cannot escape its invocation.
pub type SourceVisitor<'visitor> = dyn FnMut(SourceNode<'_>) -> ControlFlow<()> + 'visitor;
