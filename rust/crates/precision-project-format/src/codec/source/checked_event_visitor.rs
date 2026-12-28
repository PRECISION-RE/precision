use std::ops::ControlFlow;

use super::CheckedSourceEvent;

/// Consumer of checked source events, lent the checkpoint of the walk that delivers them.
pub(super) type CheckedEventVisitor<'visit, 'source> = dyn FnMut(CheckedSourceEvent<'source>, &dyn Fn() -> ControlFlow<()>) -> ControlFlow<()>
    + 'visit;
