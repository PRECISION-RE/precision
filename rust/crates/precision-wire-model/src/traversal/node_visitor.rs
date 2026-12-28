use std::ops::ControlFlow;

use super::WireNode;

/// Node callback whose borrowed references cannot escape the invocation.
///
/// ```compile_fail
/// use std::ops::ControlFlow;
/// use precision_wire_model::{project, WireNode};
/// let values = vec![1u8];
/// let mut escaped = None;
/// let _ = project(&values, &mut |node: WireNode<'_>| {
///     escaped = Some(node);
///     ControlFlow::Continue(())
/// });
/// drop(escaped);
/// ```
pub type NodeVisitor<'a> = dyn FnMut(WireNode<'_>) -> ControlFlow<()> + 'a;
