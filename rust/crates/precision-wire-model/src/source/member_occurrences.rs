use super::collection_state::{CollectionPreparation, CollectionState, admit_consumer};
use super::{CollectionSourceError, SourceNode, SourceObject, SourceOccurrence};
use crate::{Projection, SourceContext, WireText};
use std::error::Error;
use std::ops::ControlFlow;

mod adapter;
mod node;
mod producer;

/// Visits checked members with authority retained only within the enclosing object scope.
///
/// # Errors
/// Original member failure or root/collection protocol violation.
pub fn visit_source_member_occurrences<'source, E: Error + 'static>(
    object: &'source SourceObject<'source>,
    visitor: &mut impl FnMut(
        WireText<'_>,
        SourceOccurrence<'source>,
        SourceNode<'_>,
    ) -> Result<ControlFlow<()>, E>,
) -> Result<Projection, CollectionSourceError<E>> {
    let mut state = CollectionState::new();
    let produced = object.visit_member_occurrences(&mut |name, occurrence| {
        state.visit(None, &occurrence, &mut |node| {
            visitor(name, occurrence, node)
        })
    });
    state.finish(produced)
}

/// Visits checked members with their state and child protocol charged to the original account.
/// The caller retains argument and returned-result storage through transfer.
///
/// # Errors
/// Original workspace, indexed consumer or producer protocol refusal.
pub fn visit_source_member_occurrences_in<'source, E: Error + 'static>(
    context: &SourceContext<'_>,
    object: &'source SourceObject<'source>,
    visitor: &mut impl FnMut(
        WireText<'_>,
        SourceOccurrence<'source>,
        SourceNode<'_>,
    ) -> Result<ControlFlow<()>, E>,
) -> Result<Projection, CollectionSourceError<E>> {
    visit_in(context, object, visitor, None)
}

/// Visits checked members within the caller's typed failure scope.
/// The caller retains the capture and result storage through transfer.
///
/// # Errors
/// Original workspace, indexed consumer or producer protocol refusal.
pub fn visit_source_member_occurrences_in_with_capture<'source, E: Error + 'static>(
    context: &SourceContext<'_>,
    object: &'source SourceObject<'source>,
    visitor: &mut impl FnMut(
        WireText<'_>,
        SourceOccurrence<'source>,
        SourceNode<'_>,
    ) -> Result<ControlFlow<()>, E>,
    capture: &crate::TypedFailureCapture,
) -> Result<Projection, CollectionSourceError<E>> {
    visit_in(context, object, visitor, Some(capture))
}

fn visit_in<'source, E: Error + 'static, Visitor>(
    context: &SourceContext<'_>,
    object: &'source SourceObject<'source>,
    visitor: &mut Visitor,
    capture: Option<&crate::TypedFailureCapture>,
) -> Result<Projection, CollectionSourceError<E>>
where
    Visitor: FnMut(
        WireText<'_>,
        SourceOccurrence<'source>,
        SourceNode<'_>,
    ) -> Result<ControlFlow<()>, E>,
{
    let _scope = crate::traversal::root_scope::RootScope::enter();
    match context
        .local_source_checkpoint()
        .map_err(CollectionSourceError::Producer)?
    {
        Some(ControlFlow::Continue(())) => {
            let consumer_bytes = size_of_val(visitor);
            return visit_locally(context, object, visitor, capture, consumer_bytes);
        }
        Some(ControlFlow::Break(())) => return Ok(Projection::Stopped),
        None => {}
    }
    let ControlFlow::Continue(consumer) = admit_consumer(context, visitor)? else {
        return Ok(Projection::Stopped);
    };
    visit_prepared(context, object, visitor, capture, consumer)
}

pub(super) fn visit_locally<'source, Domain, Visitor>(
    context: &SourceContext<'_>,
    object: &'source SourceObject<'source>,
    visitor: &mut Visitor,
    capture: Option<&crate::TypedFailureCapture>,
    consumer_bytes: usize,
) -> Result<Projection, CollectionSourceError<Domain>>
where
    Domain: Error + 'static,
    Visitor: FnMut(
        WireText<'_>,
        SourceOccurrence<'source>,
        SourceNode<'_>,
    ) -> Result<ControlFlow<()>, Domain>,
{
    let bytes = consumer_bytes
        .checked_add(size_of::<(
            &mut Visitor,
            WireText<'_>,
            SourceOccurrence<'source>,
        )>())
        .ok_or(CollectionSourceError::Producer(
            crate::ProjectionError::WorkspaceSizeOverflow,
        ))?;
    super::collection_state::visit_local_collection(
        context,
        capture,
        object,
        produce_locally::<Domain, Visitor>,
        visitor,
        bytes,
    )
}

fn produce_locally<'source, Domain, Visitor>(
    object: &'source SourceObject<'source>,
    context: &SourceContext<'_>,
    state: &mut CollectionState<'_, Domain>,
    visitor: &mut Visitor,
) -> ControlFlow<()>
where
    Domain: Error + 'static,
    Visitor: FnMut(
        WireText<'_>,
        SourceOccurrence<'source>,
        SourceNode<'_>,
    ) -> Result<ControlFlow<()>, Domain>,
{
    object.visit_member_occurrences(&mut |name, occurrence| {
        state.visit_locally(context, &occurrence, &mut |root| {
            visitor(name, occurrence, root)
        })
    })
}

pub(super) fn visit_prepared<'source, 'account, E: Error + 'static, Visitor>(
    context: &SourceContext<'account>,
    object: &'source SourceObject<'source>,
    visitor: &mut Visitor,
    capture: Option<&crate::TypedFailureCapture>,
    consumer: crate::ScratchGrant<'account>,
) -> Result<Projection, CollectionSourceError<E>>
where
    Visitor: FnMut(
        WireText<'_>,
        SourceOccurrence<'source>,
        SourceNode<'_>,
    ) -> Result<ControlFlow<()>, E>,
{
    let _scope = crate::traversal::root_scope::RootScope::enter();
    let consumer = consumer;
    let ControlFlow::Continue(mut preparation) = CollectionPreparation::new(context)? else {
        return Ok(Projection::Stopped);
    };
    if preparation.finish_construction()?.is_break() {
        return Ok(Projection::Stopped);
    }
    let bytes = producer::bootstrap_bytes::<E, Visitor>()
        .map_err(crate::traversal::root_scope::record_fault)
        .map_err(CollectionSourceError::Producer)?;
    let state = (context, object);
    preparation.visit(
        visitor,
        consumer,
        state,
        producer::from_state::<E, Visitor>,
        bytes,
        capture,
    )
}
