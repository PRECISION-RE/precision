use std::ops::ControlFlow;

/// Checked root delivery of one scoped consumer thunk.
pub(crate) type RootDelivery<'scope> =
    dyn FnMut(&mut dyn FnMut() -> ControlFlow<()>) -> ControlFlow<()> + 'scope;
