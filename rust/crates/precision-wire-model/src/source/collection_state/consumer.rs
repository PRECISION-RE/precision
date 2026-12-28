use std::{error::Error, ops::ControlFlow};

use super::CollectionState;
use crate::source::{SourceNode, SourceValue, project_source_in};
use crate::traversal::protocol_slot::ProtocolSlot;
use crate::traversal::root_scope::Located;
use crate::{
    Projection, ProjectionError, ScratchGrant, ScratchRefusal, SourceContext, projection_checkpoint,
};

type CollectionConsumer<'call, State, Visitor> = (&'call mut State, &'call mut Visitor);

pub(super) fn from_state<'call, 'capture, E: Error + 'static, Visitor>(
    state: CollectionConsumer<'call, CollectionState<'capture, E>, Visitor>,
) -> impl FnMut(SourceNode<'_>) -> ControlFlow<()> + 'call
where
    'capture: 'call,
    Visitor: 'call + FnMut(SourceNode<'_>) -> Result<ControlFlow<()>, E>,
{
    move |node| state.0.consume(state.1, node)
}

pub(super) fn frame_bytes<E: Error + 'static, Visitor>(
    visitor: &Visitor,
) -> Result<u64, ProjectionError>
where
    Visitor: FnMut(SourceNode<'_>) -> Result<ControlFlow<()>, E>,
{
    measured_frame_bytes::<E, Visitor>(size_of_val(visitor))
}

fn measured_frame_bytes<E: Error + 'static, Visitor>(
    visitor_bytes: usize,
) -> Result<u64, ProjectionError>
where
    Visitor: FnMut(SourceNode<'_>) -> Result<ControlFlow<()>, E>,
{
    fn measure<State, Callback, Constructor, E: Error + 'static>(
        _: Constructor,
        visitor_bytes: usize,
    ) -> Result<u64, ProjectionError>
    where
        Constructor: FnOnce(State) -> Callback,
    {
        crate::checked_workspace_size(
            0,
            &[
                visitor_bytes,
                size_of::<State>(),
                size_of::<State>(),
                size_of::<Constructor>(),
                size_of::<fn(State) -> Callback>(),
                size_of::<Result<ControlFlow<(), ScratchGrant<'_>>, Located>>(),
                size_of::<Result<ControlFlow<(), ScratchGrant<'_>>, Located>>(),
                size_of::<Result<ScratchGrant<'_>, ScratchRefusal>>(),
                size_of::<Result<ScratchGrant<'_>, Located>>(),
                size_of::<Result<u64, ProjectionError>>(),
                size_of::<ScratchGrant<'_>>(),
                size_of::<ScratchGrant<'_>>(),
                size_of::<Result<Projection, ProjectionError>>(),
                size_of::<Result<Projection, ProjectionError>>(),
                size_of::<SourceNode<'_>>(),
                size_of::<SourceNode<'_>>(),
                size_of::<Result<ControlFlow<()>, E>>(),
                size_of::<Result<ControlFlow<()>, E>>(),
                size_of::<crate::CollectionSourceError<E>>(),
            ],
        )
    }
    measure::<_, _, _, E>(from_state::<E, Visitor>, visitor_bytes)
}

fn admit_consumer_handoff<'call, 'capture: 'call, 'account, E, Visitor, Callback>(
    context: &SourceContext<'account>,
    _: fn(CollectionConsumer<'call, CollectionState<'capture, E>, Visitor>) -> Callback,
) -> Result<ControlFlow<(), ScratchGrant<'account>>, Located>
where
    E: Error + 'static,
{
    crate::traversal::protocol_slot_transfer::admit_handoff::<Callback>(context)
}

pub(super) fn project_in<E: Error + 'static, Visitor>(
    context: &SourceContext<'_>,
    state: &mut CollectionState<'_, E>,
    element: &dyn SourceValue,
    visitor: &mut Visitor,
) -> Result<Projection, ProjectionError>
where
    Visitor: FnMut(SourceNode<'_>) -> Result<ControlFlow<()>, E>,
{
    if projection_checkpoint()?.is_break() {
        return Ok(Projection::Stopped);
    }
    let bytes =
        frame_bytes::<E, Visitor>(visitor).map_err(crate::traversal::root_scope::record_fault)?;
    project_with_bytes(context, state, element, visitor, bytes)
}

pub(super) fn project_prepared_in<E: Error + 'static, Visitor>(
    context: &SourceContext<'_>,
    state: &mut CollectionState<'_, E>,
    element: &dyn SourceValue,
    visitor: &mut crate::traversal::protocol_slot_resident::ProtocolSlotResident<'_, Visitor>,
) -> Result<Projection, ProjectionError>
where
    Visitor: FnMut(SourceNode<'_>) -> Result<ControlFlow<()>, E>,
{
    if projection_checkpoint()?.is_break() {
        return Ok(Projection::Stopped);
    }
    let bytes = measured_frame_bytes::<E, Visitor>(0)
        .map_err(crate::traversal::root_scope::record_fault)?;
    project_with_bytes(context, state, element, &mut visitor.slot.value, bytes)
}

fn project_with_bytes<E: Error + 'static, Visitor>(
    context: &SourceContext<'_>,
    state: &mut CollectionState<'_, E>,
    element: &dyn SourceValue,
    visitor: &mut Visitor,
    bytes: u64,
) -> Result<Projection, ProjectionError>
where
    Visitor: FnMut(SourceNode<'_>) -> Result<ControlFlow<()>, E>,
{
    if projection_checkpoint()?.is_break() {
        return Ok(Projection::Stopped);
    }
    let _scope = crate::traversal::root_scope::RootScope::enter();
    let frame = context
        .reserve(1, bytes)
        .map_err(|source| crate::traversal::root_scope::record_fault(source.into()));
    if projection_checkpoint()?.is_break() {
        return Ok(Projection::Stopped);
    }
    let frame = frame?;
    let ControlFlow::Continue(handoff) = admit_consumer_handoff(context, from_state::<E, Visitor>)
        .map_err(|located| located.cause)?
    else {
        return Ok(Projection::Stopped);
    };
    let state = (state, visitor);
    let ControlFlow::Continue(mut callback) = ProtocolSlot::new_checked_in_from_state_transfer(
        context,
        0,
        state,
        from_state::<E, Visitor>,
    )
    .map_err(|located| located.cause)?
    else {
        return Ok(Projection::Stopped);
    };
    if callback
        .finish_construction()
        .map_err(|located| located.cause)?
        .is_break()
    {
        return Ok(Projection::Stopped);
    }
    drop(handoff);
    if projection_checkpoint()?.is_break() {
        return Ok(Projection::Stopped);
    }
    let bytes = crate::SourceProjectionBootstrap::<dyn SourceValue + '_>::factory_bytes()
        .map_err(crate::traversal::root_scope::record_fault)?;
    let factory = context
        .reserve(1, bytes)
        .map_err(|source| crate::traversal::root_scope::record_fault(source.into()));
    if projection_checkpoint()?.is_break() {
        return Ok(Projection::Stopped);
    }
    let factory = factory?;
    let bootstrap = match crate::SourceProjectionBootstrap::new(context) {
        Ok(ControlFlow::Continue(bootstrap)) => bootstrap,
        Ok(ControlFlow::Break(())) => return Ok(Projection::Stopped),
        Err(source) => return Err(source),
    };
    drop(factory);
    if projection_checkpoint()?.is_break() {
        return Ok(Projection::Stopped);
    }
    let projected = project_source_in(bootstrap, element, &mut callback.resident.slot.value);
    drop(callback.resident);
    drop(frame);
    let checkpoint = projection_checkpoint();
    drop(callback.scope);
    match projected {
        Err(source) => Err(source),
        Ok(projection) => match checkpoint? {
            ControlFlow::Continue(()) => Ok(projection),
            ControlFlow::Break(()) => Ok(Projection::Stopped),
        },
    }
}
