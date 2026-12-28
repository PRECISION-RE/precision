use std::{error::Error, ops::ControlFlow};

use super::{finish_cleanup, producer_error};
use crate::{
    CollectionSourceError, Projection, ProjectionError, ScratchGrant, ScratchRefusal,
    SourceContext, SourceFieldVisitError, SourceNode, SourceOccurrence, WireText,
    checked_workspace_size, projection_checkpoint,
    source::collection_state::admit_consumer_bytes,
    traversal::{
        protocol_slot::ProtocolSlot, protocol_slot_transfer::admit_handoff,
        root_scope::record_fault,
    },
};

pub(super) fn admit_setup<'account, E, State, Matcher, Constructor>(
    context: &SourceContext<'account>,
    _: Constructor,
    route_bytes: usize,
) -> Result<ControlFlow<(), ScratchGrant<'account>>, SourceFieldVisitError<E>>
where
    E: Error + 'static,
    Constructor: FnOnce(State) -> Matcher,
{
    if projection_checkpoint().map_err(producer_error)?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let bytes = checked_workspace_size(
        0,
        &[
            size_of::<State>(),
            size_of::<State>(),
            size_of::<Constructor>(),
            size_of::<fn(State) -> Matcher>(),
            route_bytes,
            size_of::<Result<ScratchGrant<'_>, ScratchRefusal>>(),
            size_of::<Result<ScratchGrant<'_>, ProjectionError>>(),
            size_of::<ScratchGrant<'_>>(),
        ],
    )
    .map_err(record_fault)
    .map_err(producer_error)?;
    let grant = context
        .reserve(1, bytes)
        .map_err(|source| record_fault(source.into()));
    if projection_checkpoint().map_err(producer_error)?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    Ok(ControlFlow::Continue(grant.map_err(producer_error)?))
}

pub(super) fn local_workspace<Domain, State, Matcher, Constructor>(
    _: Constructor,
    route_bytes: usize,
    visitor_bytes: usize,
) -> Result<u64, SourceFieldVisitError<Domain>>
where
    Domain: Error + 'static,
    Constructor: FnOnce(State) -> Matcher,
{
    checked_workspace_size(
        0,
        &[
            size_of::<State>(),
            size_of::<Constructor>(),
            size_of::<Matcher>(),
            route_bytes,
            visitor_bytes,
            size_of::<Result<Projection, CollectionSourceError<Domain>>>(),
            size_of::<Result<Projection, SourceFieldVisitError<Domain>>>(),
            size_of::<Result<ControlFlow<(), Projection>, SourceFieldVisitError<Domain>>>(),
        ],
    )
    .map_err(record_fault)
    .map_err(producer_error)
}

/// Retains the matcher while the collection visits through a separately admitted borrow.
pub(super) fn visit_charged<'account, E, State, Matcher, Visit>(
    context: &SourceContext<'account>,
    setup: ScratchGrant<'account>,
    state: State,
    constructor: fn(State) -> Matcher,
    visit: Visit,
) -> Result<Projection, SourceFieldVisitError<E>>
where
    E: Error + 'static,
    Visit: FnOnce(
        &mut Matcher,
        ScratchGrant<'account>,
    ) -> Result<Projection, CollectionSourceError<E>>,
{
    if projection_checkpoint().map_err(producer_error)?.is_break() {
        return Ok(Projection::Stopped);
    }
    let receiving_bytes = checked_workspace_size(
        0,
        &[
            size_of::<Visit>(),
            size_of::<ControlFlow<(), ScratchGrant<'account>>>(),
            size_of::<Result<ControlFlow<(), ScratchGrant<'account>>, CollectionSourceError<E>>>(),
            size_of::<Result<ScratchGrant<'account>, ScratchRefusal>>(),
            size_of::<Result<ScratchGrant<'account>, ProjectionError>>(),
            size_of::<ScratchGrant<'account>>(),
            size_of::<Result<Projection, CollectionSourceError<E>>>(),
            size_of::<Result<Projection, SourceFieldVisitError<E>>>(),
        ],
    )
    .map_err(record_fault)
    .map_err(producer_error)?;
    let receiving = context
        .reserve(1, receiving_bytes)
        .map_err(|source| record_fault(source.into()));
    if projection_checkpoint().map_err(producer_error)?.is_break() {
        return Ok(Projection::Stopped);
    }
    let receiving = receiving.map_err(producer_error)?;
    let outcome = (|| {
        let ControlFlow::Continue(handoff) =
            admit_handoff::<Matcher>(context).map_err(|located| producer_error(located.cause))?
        else {
            return Ok(Projection::Stopped);
        };
        let ControlFlow::Continue(mut matcher) =
            ProtocolSlot::new_checked_in_from_state_transfer(context, 0, state, constructor)
                .map_err(|located| producer_error(located.cause))?
        else {
            return Ok(Projection::Stopped);
        };
        let ControlFlow::Continue(consumer) =
            admit_consumer_bytes::<E>(context, size_of::<&mut Matcher>())
                .map_err(SourceFieldVisitError::Occurrences)?
        else {
            return Ok(Projection::Stopped);
        };
        if matcher
            .finish_construction()
            .map_err(|located| producer_error(located.cause))?
            .is_break()
        {
            return Ok(Projection::Stopped);
        }
        drop(handoff);
        drop(setup);
        if projection_checkpoint().map_err(producer_error)?.is_break() {
            return Ok(Projection::Stopped);
        }
        visit(&mut matcher.resident.slot.value, consumer)
            .map_err(SourceFieldVisitError::Occurrences)
    })();
    drop(receiving);
    finish_cleanup(outcome)
}

pub(super) fn named<'call, 'account: 'call, E, Visitor>(
    (context, name, visitor): (
        Option<&'call SourceContext<'account>>,
        &'call str,
        &'call mut Visitor,
    ),
) -> impl FnMut(WireText<'_>, SourceOccurrence<'_>, SourceNode<'_>) -> Result<ControlFlow<()>, E> + 'call
where
    E: Error + 'static,
    Visitor:
        FnMut(usize, SourceOccurrence<'_>, SourceNode<'_>) -> Result<ControlFlow<()>, E> + ?Sized,
{
    let mut index = 0_usize;
    move |member, occurrence, node| {
        let current = index;
        let Some(next) = index.checked_add(1) else {
            record_fault(ProjectionError::WorkspaceSizeOverflow);
            return Ok(ControlFlow::Break(()));
        };
        index = next;
        match member.try_equals_with_context(name, context) {
            Ok(ControlFlow::Continue(true)) => visitor(current, occurrence, node),
            Ok(ControlFlow::Continue(false)) => Ok(ControlFlow::Continue(())),
            Ok(ControlFlow::Break(())) => Ok(ControlFlow::Break(())),
            Err(source) => {
                record_fault(source);
                Ok(ControlFlow::Break(()))
            }
        }
    }
}

pub(super) fn positional<E, Visitor>(
    (position, visitor): (usize, &mut Visitor),
) -> impl FnMut(SourceOccurrence<'_>, SourceNode<'_>) -> Result<ControlFlow<()>, E> + '_
where
    E: Error + 'static,
    Visitor:
        FnMut(usize, SourceOccurrence<'_>, SourceNode<'_>) -> Result<ControlFlow<()>, E> + ?Sized,
{
    let mut remaining = position;
    let mut visited = false;
    move |occurrence, node| {
        if remaining != 0 {
            remaining -= 1;
        } else if !visited {
            visited = true;
            return visitor(position, occurrence, node);
        }
        Ok(ControlFlow::Continue(()))
    }
}
