use std::ops::ControlFlow;

/// What one detachment borrows: the caller's state with its refusal selector, and its checkpoint.
pub(super) type RefusalTransfer<'state, State, Refusal> = (
    (&'state mut State, fn(&mut State, Refusal)),
    fn(&mut State) -> ControlFlow<()>,
);
