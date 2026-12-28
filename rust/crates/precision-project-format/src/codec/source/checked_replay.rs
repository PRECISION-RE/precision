use std::ops::ControlFlow;

pub(super) fn checkpoint_result(checkpoint: &dyn Fn() -> ControlFlow<()>) -> Result<(), ()> {
    match checkpoint() {
        ControlFlow::Continue(()) => Ok(()),
        ControlFlow::Break(()) => Err(()),
    }
}
