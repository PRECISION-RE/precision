use std::{cell::Cell, convert::Infallible, ops::ControlFlow};

use crate::traversal::root_protocol::RootDelivery;
use crate::{ProjectionError, SourceNode, SourceValue, StagedSource, TypedFailureCapture};

/// Consumer of the staged entrance of one source root.
type StagedConsumer<'visitor> =
    dyn for<'scope> FnMut(StagedSource<'scope>) -> ControlFlow<()> + 'visitor;

fn consume<'node: 'call, 'call, 'visitor: 'call>(
    state: (StagedSource<'node>, &'call mut StagedConsumer<'visitor>),
) -> impl FnMut() -> ControlFlow<()> + 'call {
    move || (state.1)(state.0)
}

fn deliver<'call, 'root: 'call, 'visitor: 'call>(
    state: (
        &'call mut RootDelivery<'root>,
        &'call mut StagedConsumer<'visitor>,
    ),
) -> impl FnMut(SourceNode<'_>) -> ControlFlow<()> + 'call {
    move |node| {
        let constructor: fn(_) -> _ = consume;
        let mut consume = constructor((StagedSource::new(node), &mut *state.1));
        (state.0)(&mut consume)
    }
}

pub(super) fn produce<'source: 'call, 'call, 'visitor: 'call, S: SourceValue + ?Sized>(
    state: (
        &'source S,
        &'call mut StagedConsumer<'visitor>,
        &'call TypedFailureCapture,
        &'call Cell<Option<ProjectionError>>,
    ),
) -> impl FnOnce(&mut RootDelivery<'_>) -> Result<ControlFlow<()>, Infallible> + 'call {
    move |delivery| {
        let constructor: fn(_) -> _ = deliver;
        let mut callback = constructor((delivery, state.1));
        match state.0.visit_staged_source_root(&mut callback) {
            Ok(flow) => Ok(flow),
            Err(source) => {
                if matches!(state.2.capture(), Ok(true)) {
                    state.3.set(Some(source));
                }
                Ok(ControlFlow::Break(()))
            }
        }
    }
}

fn consumer_bytes<'node: 'call, 'call, 'visitor: 'call, Consumer, Constructor>(
    _: Constructor,
) -> Result<u64, ProjectionError>
where
    Constructor: FnOnce((StagedSource<'node>, &'call mut StagedConsumer<'visitor>)) -> Consumer,
{
    crate::checked_workspace_size(
        0,
        &[
            size_of::<Constructor>(),
            size_of::<(StagedSource<'node>, &'call mut StagedConsumer<'visitor>)>(),
            size_of::<Consumer>(),
            size_of::<Consumer>(),
            size_of::<fn((StagedSource<'node>, &'call mut StagedConsumer<'visitor>)) -> Consumer>(),
            size_of::<&mut dyn FnMut() -> ControlFlow<()>>(),
            size_of::<ControlFlow<()>>(),
            size_of::<ControlFlow<()>>(),
        ],
    )
}

fn callback_bytes<'call, 'root: 'call, 'visitor: 'call, Callback, Constructor>(
    _: Constructor,
) -> Result<u64, ProjectionError>
where
    Constructor: FnOnce(
        (
            &'call mut RootDelivery<'root>,
            &'call mut StagedConsumer<'visitor>,
        ),
    ) -> Callback,
{
    crate::checked_workspace_size(
        consumer_bytes(consume)?,
        &[
            size_of::<Constructor>(),
            size_of::<(
                &'call mut RootDelivery<'root>,
                &'call mut StagedConsumer<'visitor>,
            )>(),
            size_of::<Callback>(),
            size_of::<Callback>(),
            size_of::<
                fn(
                    (
                        &'call mut RootDelivery<'root>,
                        &'call mut StagedConsumer<'visitor>,
                    ),
                ) -> Callback,
            >(),
            size_of::<SourceNode<'_>>(),
        ],
    )
}

pub(super) fn delivery_bytes() -> Result<usize, ProjectionError> {
    usize::try_from(callback_bytes(deliver)?).map_err(|_| ProjectionError::WorkspaceSizeOverflow)
}

pub(super) fn caller_bytes<S: SourceValue + ?Sized, State, Producer, Constructor>(
    _: Constructor,
) -> Result<u64, ProjectionError>
where
    Constructor: FnOnce(State) -> Producer,
{
    use crate::traversal::root_scope::Located;
    use crate::{
        Projection, ScratchGrant, ScratchRefusal, SourceContext, TypedFailureBoundaryError,
    };

    crate::checked_workspace_size(
        0,
        &[
            size_of::<TypedFailureCapture>(),
            size_of::<Cell<Option<ProjectionError>>>(),
            // The outer failure boundary moves these inputs into its continuation.
            size_of::<(
                &SourceContext<'_>,
                &S,
                &mut dyn for<'scope> FnMut(StagedSource<'scope>) -> ControlFlow<()>,
                ScratchGrant<'_>,
                Option<ScratchGrant<'_>>,
            )>(),
            // The root protocol receives the inner producer state separately.
            size_of::<State>(),
            size_of::<State>(),
            size_of::<fn(State) -> Producer>(),
            size_of::<Result<usize, ProjectionError>>(),
            size_of::<usize>(),
            size_of::<Result<Result<Projection, Infallible>, Located>>(),
            size_of::<Result<Projection, ProjectionError>>(),
            size_of::<Result<Projection, TypedFailureBoundaryError<ProjectionError>>>(),
            size_of::<Result<Projection, ProjectionError>>(),
            size_of::<Result<ScratchGrant<'_>, ScratchRefusal>>(),
            size_of::<Result<ScratchGrant<'_>, ProjectionError>>(),
        ],
    )
}
