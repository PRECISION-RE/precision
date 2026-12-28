use std::{convert::Infallible, ops::ControlFlow};

use crate::traversal::root_protocol::RootDelivery;
use crate::{SourceNode, SourceValue, SourceVisitor};

mod consumer;
mod delivery;
mod state;

use consumer::SourceProjectionConsumer;
use delivery::SourceProjectionDelivery;
pub(super) use state::SourceProjectionProducer;

fn consume<'node, 'call, 'visitor: 'call>(
    state: SourceProjectionConsumer<'node, 'call, 'visitor>,
) -> impl FnMut() -> ControlFlow<()> + 'call
where
    'node: 'call,
{
    move || (state.1)(state.0)
}

fn deliver<'call, 'root: 'call, 'visitor: 'call>(
    state: SourceProjectionDelivery<'call, 'root, 'visitor>,
) -> impl FnMut(SourceNode<'_>) -> ControlFlow<()> + 'call {
    move |node| {
        let constructor: fn(_) -> _ = consume;
        let mut consume = constructor((node, &mut *state.1));
        (state.0)(&mut consume)
    }
}

pub(super) fn produce<'source: 'call, 'call, 'visitor: 'call, S: SourceValue + ?Sized>(
    state: SourceProjectionProducer<&'source S, &'call mut SourceVisitor<'visitor>>,
) -> impl FnOnce(&mut RootDelivery<'_>) -> Result<ControlFlow<()>, Infallible> + 'call {
    move |delivery| {
        let constructor: fn(_) -> _ = deliver;
        let mut callback = constructor((delivery, state.1));
        Ok(state.0.visit_source_root(&mut callback))
    }
}

fn consumer_bytes<'node: 'call, 'call, 'visitor: 'call, Consumer, Constructor>(
    _: Constructor,
) -> Result<u64, crate::ProjectionError>
where
    Constructor: FnOnce(SourceProjectionConsumer<'node, 'call, 'visitor>) -> Consumer,
{
    crate::checked_workspace_size(
        0,
        &[
            size_of::<Constructor>(),
            size_of::<SourceProjectionConsumer<'node, 'call, 'visitor>>(),
            size_of::<Consumer>(),
            size_of::<Consumer>(),
            size_of::<fn(SourceProjectionConsumer<'node, 'call, 'visitor>) -> Consumer>(),
            size_of::<&mut dyn FnMut() -> ControlFlow<()>>(),
            size_of::<ControlFlow<()>>(),
            size_of::<ControlFlow<()>>(),
        ],
    )
}

fn callback_bytes<'call, 'root: 'call, 'visitor: 'call, Callback, Constructor>(
    _: Constructor,
) -> Result<u64, crate::ProjectionError>
where
    Constructor: FnOnce(SourceProjectionDelivery<'call, 'root, 'visitor>) -> Callback,
{
    crate::checked_workspace_size(
        consumer_bytes(consume)?,
        &[
            size_of::<Constructor>(),
            size_of::<SourceProjectionDelivery<'call, 'root, 'visitor>>(),
            size_of::<Callback>(),
            size_of::<Callback>(),
            size_of::<fn(SourceProjectionDelivery<'call, 'root, 'visitor>) -> Callback>(),
            size_of::<SourceNode<'_>>(),
        ],
    )
}

pub(super) fn delivery_bytes() -> Result<usize, crate::ProjectionError> {
    usize::try_from(callback_bytes(deliver)?)
        .map_err(|_| crate::ProjectionError::WorkspaceSizeOverflow)
}
