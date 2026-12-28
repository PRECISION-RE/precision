use std::{error::Error, marker::PhantomData, ops::ControlFlow};

use super::adapter::{self, MemberAdapter};
use crate::source::collection_state::{CollectionState, adapter_bootstrap_bytes, admit_adapter};
use crate::traversal::protocol_slot::ProtocolSlot;
use crate::{
    ProjectionError, ScratchGrant, SourceContext, SourceNode, SourceObject, SourceOccurrence,
    WireText, projection_checkpoint,
};

pub(super) type MemberProducer<'call, 'source, 'account> = (
    &'call SourceContext<'account>,
    &'source SourceObject<'source>,
);

pub(super) fn from_state<'call, 'source: 'call, 'account: 'call, E: Error + 'static, Visitor>(
    state: MemberProducer<'call, 'source, 'account>,
) -> impl FnOnce(
    &mut CollectionState<'_, E>,
    &mut Visitor,
    ScratchGrant<'account>,
) -> Result<ControlFlow<()>, ProjectionError>
+ 'call
where
    Visitor: 'call
        + FnMut(WireText<'_>, SourceOccurrence<'source>, SourceNode<'_>) -> Result<ControlFlow<()>, E>,
{
    move |collection, visitor, bootstrap| {
        let ControlFlow::Continue(handoff) =
            admit_adapter(state.0, adapter::from_state::<E, Visitor>)
                .map_err(|located| located.cause)?
        else {
            return Ok(ControlFlow::Break(()));
        };
        let adapter = (&mut *collection, visitor, state.0, PhantomData);
        let child_bytes = adapter::child_bytes::<E, Visitor>()
            .map_err(crate::traversal::root_scope::record_fault)?;
        let ControlFlow::Continue(mut callback) = ProtocolSlot::new_checked_in_from_state_transfer(
            state.0,
            child_bytes
                .checked_add(size_of::<ScratchGrant<'account>>())
                .ok_or_else(|| {
                    crate::traversal::root_scope::record_fault(
                        ProjectionError::WorkspaceSizeOverflow,
                    )
                })?,
            adapter,
            adapter::from_state::<E, Visitor>,
        )
        .map_err(|located| located.cause)?
        else {
            return Ok(ControlFlow::Break(()));
        };
        if callback
            .finish_construction()
            .map_err(|located| located.cause)?
            .is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        drop(handoff);
        if projection_checkpoint()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        drop(bootstrap);
        if projection_checkpoint()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let outcome = state
            .1
            .visit_member_occurrences(&mut callback.resident.slot.value);
        let (scope, resident_scope, adapter_grant) = callback.retire_value();
        collection
            .check_completion(outcome)
            .map_err(crate::traversal::root_scope::record_fault)?;
        drop(adapter_grant);
        let checkpoint = projection_checkpoint();
        drop(resident_scope);
        drop(scope);
        match checkpoint? {
            ControlFlow::Continue(()) => Ok(outcome),
            ControlFlow::Break(()) => Ok(ControlFlow::Break(())),
        }
    }
}

pub(super) fn bootstrap_bytes<
    'call,
    'capture: 'call,
    'source: 'call,
    'account: 'call,
    E: Error + 'static,
    Visitor,
>() -> Result<usize, ProjectionError>
where
    Visitor: 'call
        + FnMut(WireText<'_>, SourceOccurrence<'source>, SourceNode<'_>) -> Result<ControlFlow<()>, E>,
{
    adapter_bootstrap_bytes::<
        MemberAdapter<
            'call,
            'account,
            CollectionState<'capture, E>,
            Visitor,
            PhantomData<&'source ()>,
        >,
        _,
        _,
    >(adapter::from_state::<E, Visitor>)
}
