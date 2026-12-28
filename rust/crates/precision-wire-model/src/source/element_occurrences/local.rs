use std::{error::Error, ops::ControlFlow};

use super::{
    CollectionSourceError, CollectionState, SourceContext, SourceNode, SourceOccurrence,
    SourceSequence,
};
use crate::{Projection, ProjectionError, SourceSequenceResume, TypedFailureCapture};

pub(in crate::source) fn visit_elements<'source, Domain, Visitor>(
    context: &SourceContext<'_>,
    sequence: &'source SourceSequence<'source>,
    visitor: &mut Visitor,
    capture: Option<&TypedFailureCapture>,
    consumer_bytes: usize,
) -> Result<Projection, CollectionSourceError<Domain>>
where
    Domain: Error + 'static,
    Visitor: FnMut(SourceOccurrence<'source>, SourceNode<'_>) -> Result<ControlFlow<()>, Domain>,
{
    let bytes = consumer_bytes
        .checked_add(size_of::<(&mut Visitor, SourceOccurrence<'source>)>())
        .ok_or(CollectionSourceError::Producer(
            crate::ProjectionError::WorkspaceSizeOverflow,
        ))?;
    let (producer, bytes) = if sequence.can_step_elements() {
        // The next step consumes the preceding resume before producing its
        // replacement. The replacement remains resident through delivery.
        let resume = size_of::<Option<SourceSequenceResume<'source>>>().max(size_of::<
            ControlFlow<(), Option<SourceSequenceResume<'source>>>,
        >());
        let bytes = bytes
            .checked_add(resume)
            .ok_or(CollectionSourceError::Producer(
                ProjectionError::WorkspaceSizeOverflow,
            ))?;
        (produce_with_steps::<Domain, Visitor> as _, bytes)
    } else {
        (produce::<Domain, Visitor> as _, bytes)
    };
    super::super::collection_state::visit_local_collection(
        context, capture, sequence, producer, visitor, bytes,
    )
}

fn produce<'source, Domain, Visitor>(
    sequence: &'source SourceSequence<'source>,
    context: &SourceContext<'_>,
    state: &mut CollectionState<'_, Domain>,
    visitor: &mut Visitor,
) -> ControlFlow<()>
where
    Domain: Error + 'static,
    Visitor: FnMut(SourceOccurrence<'source>, SourceNode<'_>) -> Result<ControlFlow<()>, Domain>,
{
    sequence.visit_element_occurrences(&mut |occurrence| {
        state.visit_locally(context, &occurrence, &mut |root| visitor(occurrence, root))
    })
}

fn produce_with_steps<'source, Domain, Visitor>(
    sequence: &'source SourceSequence<'source>,
    context: &SourceContext<'_>,
    state: &mut CollectionState<'_, Domain>,
    visitor: &mut Visitor,
) -> ControlFlow<()>
where
    Domain: Error + 'static,
    Visitor: FnMut(SourceOccurrence<'source>, SourceNode<'_>) -> Result<ControlFlow<()>, Domain>,
{
    let mut previous = None;
    while let Some(selected) = sequence.next_element(previous.take())? {
        let occurrence = SourceOccurrence::at(sequence, selected.position());
        state.visit_locally(context, &occurrence, &mut |root| visitor(occurrence, root))?;
        previous = Some(selected);
    }
    ControlFlow::Continue(())
}
