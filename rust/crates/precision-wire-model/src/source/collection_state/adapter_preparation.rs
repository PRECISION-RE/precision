use std::ops::ControlFlow;

use crate::traversal::root_scope::Located;
use crate::{ProjectionError, ScratchGrant, ScratchRefusal, SourceContext};

/// Admission for one concrete collection adapter handoff.
pub(in crate::source) fn admit<'account, State, Callback>(
    context: &SourceContext<'account>,
    _: fn(State) -> Callback,
) -> Result<ControlFlow<(), ScratchGrant<'account>>, Located> {
    crate::traversal::protocol_slot_transfer::admit_handoff::<Callback>(context)
}

/// Producer bootstrap for constructing and delivering one collection adapter.
pub(in crate::source) fn bootstrap_bytes<State, Callback, Constructor>(
    _: Constructor,
) -> Result<usize, ProjectionError>
where
    Constructor: FnOnce(State) -> Callback,
{
    let bytes = crate::checked_workspace_size(
        0,
        &[
            size_of::<State>(),
            size_of::<State>(),
            size_of::<Constructor>(),
            size_of::<fn(State) -> Callback>(),
            size_of::<Result<ControlFlow<(), ScratchGrant<'_>>, Located>>(),
            size_of::<Result<ControlFlow<(), ScratchGrant<'_>>, Located>>(),
            size_of::<Result<ScratchGrant<'_>, ScratchRefusal>>(),
            size_of::<Result<ScratchGrant<'_>, Located>>(),
            size_of::<ScratchGrant<'_>>(),
            size_of::<ScratchGrant<'_>>(),
            size_of::<Result<ControlFlow<()>, ProjectionError>>(),
            size_of::<usize>(),
            size_of::<usize>(),
        ],
    )?;
    usize::try_from(bytes).map_err(|_| ProjectionError::WorkspaceSizeOverflow)
}
