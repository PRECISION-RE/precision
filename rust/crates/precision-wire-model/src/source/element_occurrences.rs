use super::collection_state::{CollectionPreparation, CollectionState, admit_consumer};
use super::{CollectionSourceError, SourceNode, SourceOccurrence, SourceSequence};
use crate::{Projection, SourceContext};
use std::error::Error;
use std::ops::ControlFlow;

mod adapter;
pub(super) mod local;
mod node;
mod producer;

/// Visits checked elements with authority retained within their enclosing sequence scope.
///
/// # Errors
/// Original element failure or root/collection protocol violation.
pub fn visit_source_element_occurrences<'source, E: Error + 'static>(
    sequence: &'source SourceSequence<'source>,
    visitor: &mut impl FnMut(SourceOccurrence<'source>, SourceNode<'_>) -> Result<ControlFlow<()>, E>,
) -> Result<Projection, CollectionSourceError<E>> {
    let mut state = CollectionState::new();
    let produced = sequence.visit_element_occurrences(&mut |occurrence| {
        state.visit(None, &occurrence, &mut |node| visitor(occurrence, node))
    });
    state.finish(produced)
}

/// Visits checked elements with their state and child protocol charged to the original account.
/// The caller retains argument and returned-result storage through transfer.
///
/// # Errors
/// Original workspace, indexed consumer or producer protocol refusal.
pub fn visit_source_element_occurrences_in<'source, E: Error + 'static>(
    context: &SourceContext<'_>,
    sequence: &'source SourceSequence<'source>,
    visitor: &mut impl FnMut(SourceOccurrence<'source>, SourceNode<'_>) -> Result<ControlFlow<()>, E>,
) -> Result<Projection, CollectionSourceError<E>> {
    let _scope = crate::traversal::root_scope::RootScope::enter();
    match context
        .local_source_checkpoint()
        .map_err(CollectionSourceError::Producer)?
    {
        Some(ControlFlow::Continue(())) => {
            let consumer_bytes = size_of_val(visitor);
            return local::visit_elements(context, sequence, visitor, None, consumer_bytes);
        }
        Some(ControlFlow::Break(())) => return Ok(Projection::Stopped),
        None => {}
    }
    let ControlFlow::Continue(consumer) = admit_consumer(context, visitor)? else {
        return Ok(Projection::Stopped);
    };
    visit_prepared(context, sequence, visitor, None, consumer)
}

pub(super) fn visit_prepared<'source, 'account, E: Error + 'static, Visitor>(
    context: &SourceContext<'account>,
    sequence: &'source SourceSequence<'source>,
    visitor: &mut Visitor,
    capture: Option<&crate::TypedFailureCapture>,
    consumer: crate::ScratchGrant<'account>,
) -> Result<Projection, CollectionSourceError<E>>
where
    Visitor: FnMut(SourceOccurrence<'source>, SourceNode<'_>) -> Result<ControlFlow<()>, E>,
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
    let state = (context, sequence);
    preparation.visit(
        visitor,
        consumer,
        state,
        producer::from_state::<E, Visitor>,
        bytes,
        capture,
    )
}
