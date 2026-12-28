use std::{error::Error, ops::ControlFlow};

use super::node::{self, MemberNode};
use crate::source::collection_state::{
    CollectionChildPreparation, CollectionState, child_bootstrap_bytes,
};
use crate::{Projection, ProjectionError, SourceContext, SourceNode, SourceOccurrence, WireText};

pub(super) type MemberAdapter<'call, 'account, State, Visitor, Marker> = (
    &'call mut State,
    &'call mut Visitor,
    &'call SourceContext<'account>,
    Marker,
);

pub(super) fn from_state<
    'call,
    'capture: 'call,
    'account: 'call,
    'source: 'call,
    E: Error + 'static,
    Visitor,
>(
    state: MemberAdapter<
        'call,
        'account,
        CollectionState<'capture, E>,
        Visitor,
        std::marker::PhantomData<&'source ()>,
    >,
) -> impl for<'text> FnMut(WireText<'text>, SourceOccurrence<'source>) -> ControlFlow<()> + 'call
where
    Visitor: 'call
        + FnMut(WireText<'_>, SourceOccurrence<'source>, SourceNode<'_>) -> Result<ControlFlow<()>, E>,
{
    move |name, occurrence| {
        if !state.0.begin_visit() {
            return ControlFlow::Break(());
        }
        let preparation = match CollectionChildPreparation::new(state.2) {
            Ok(ControlFlow::Continue(preparation)) => preparation,
            Ok(ControlFlow::Break(())) => {
                return state.0.complete_visit(Ok(Projection::Stopped));
            }
            Err(source) => return state.0.complete_visit(Err(source)),
        };
        let node = (&mut *state.1, name, occurrence);
        preparation.visit(state.0, &occurrence, node, node::from_state::<E, Visitor>)
    }
}

pub(super) fn child_bytes<
    'call,
    'text: 'call,
    'source: 'call,
    'account: 'call,
    E: Error + 'static,
    Visitor,
>() -> Result<usize, ProjectionError>
where
    Visitor: 'call
        + FnMut(WireText<'_>, SourceOccurrence<'source>, SourceNode<'_>) -> Result<ControlFlow<()>, E>,
{
    let child = child_bootstrap_bytes::<MemberNode<'call, 'text, 'source, Visitor>, _, _>(
        node::from_state::<E, Visitor>,
    )?;
    let child = u64::try_from(child).map_err(|_| ProjectionError::WorkspaceSizeOverflow)?;
    let bytes = crate::checked_workspace_size(
        child,
        &[
            size_of::<WireText<'text>>(),
            size_of::<SourceOccurrence<'source>>(),
            size_of::<Result<ControlFlow<()>, ProjectionError>>(),
        ],
    )?;
    usize::try_from(bytes).map_err(|_| ProjectionError::WorkspaceSizeOverflow)
}
