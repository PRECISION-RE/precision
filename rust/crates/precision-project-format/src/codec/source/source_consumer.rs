use std::ops::ControlFlow;

use precision_wire_model::{SourceContext, SourceNode};

/// Consumer of a projected source root and the charged context it was read under.
pub(super) type SourceConsumer<'consume> =
    dyn FnMut(&SourceContext<'_>, SourceNode<'_>) -> ControlFlow<()> + 'consume;
