use std::{error::Error, ops::ControlFlow};

use super::{CollectionSourceError, CollectionState, SourceContext, SourceNode};
use crate::{Projection, ProjectionError, TypedFailureCapture};

pub(in crate::source) fn visit_local_collection<Domain, Visitor, ProducerState>(
    context: &SourceContext<'_>,
    enclosing_capture: Option<&TypedFailureCapture>,
    producer_state: ProducerState,
    produce: fn(
        ProducerState,
        &SourceContext<'_>,
        &mut CollectionState<'_, Domain>,
        &mut Visitor,
    ) -> ControlFlow<()>,
    visitor: &mut Visitor,
    delivery_bytes: usize,
) -> Result<Projection, CollectionSourceError<Domain>>
where
    Domain: Error + 'static,
{
    type Outcome<Domain> = Result<Projection, CollectionSourceError<Domain>>;
    let producer_bytes = size_of_val(&produce);
    let visiting = crate::source::projection::local_source_root_bytes().and_then(|root| {
        crate::checked_workspace_size(
            root,
            &[
                size_of::<CollectionState<'_, Domain>>(),
                size_of::<(
                    &SourceContext<'_>,
                    &mut CollectionState<'_, Domain>,
                    &mut Visitor,
                )>(),
                size_of::<ProducerState>(),
                producer_bytes,
                delivery_bytes,
                size_of::<SourceNode<'_>>(),
                size_of::<Result<ControlFlow<()>, Domain>>(),
                size_of::<Result<ControlFlow<()>, ProjectionError>>(),
            ],
        )
    });
    let finishing = crate::checked_workspace_size(
        0,
        &[
            size_of::<CollectionState<'_, Domain>>(),
            size_of::<ControlFlow<()>>(),
            size_of::<Outcome<Domain>>(),
            size_of::<Result<bool, ProjectionError>>(),
        ],
    );
    let transfer = size_of::<Outcome<Domain>>()
        .max(size_of::<Option<Outcome<Domain>>>())
        .max(size_of::<
            Result<ControlFlow<(), Projection>, CollectionSourceError<Domain>>,
        >())
        .max(size_of::<Result<Option<ControlFlow<()>>, ProjectionError>>())
        as u64;
    // The producer and its root protocol finish before the state moves its
    // selected cause into the scratch continuation's outcome.
    let bytes = visiting
        .and_then(|visiting| {
            crate::checked_workspace_size(
                visiting.max(finishing?).max(transfer),
                &[
                    size_of::<Option<TypedFailureCapture>>(),
                    size_of::<Option<&TypedFailureCapture>>(),
                ],
            )
        })
        .map_err(CollectionSourceError::Producer)?;
    let mut fallback = None;
    let visited = context.with_local_scratch(
        bytes,
        || {
            if context
                .require_local_source_checkpoint()
                .map_err(crate::traversal::root_scope::record_fault)
                .map_err(CollectionSourceError::Producer)?
                .is_break()
            {
                return Ok(Projection::Stopped);
            }
            let capture =
                enclosing_capture.unwrap_or_else(|| fallback.insert(TypedFailureCapture::new()));
            let outcome = {
                let mut state = CollectionState::with_capture(capture);
                let produced = produce(producer_state, context, &mut state, visitor);
                state.finish(produced)
            };
            match outcome {
                Ok(projected) => Ok(projected),
                Err(source) if capture.owns_stop() => Err(source),
                Err(source) => match capture.capture() {
                    Ok(true) => Err(source),
                    Ok(false) => Ok(Projection::Stopped),
                    Err(prior) => Err(CollectionSourceError::Producer(prior)),
                },
            }
        },
        CollectionSourceError::Producer,
    )?;
    Ok(visited.continue_value().unwrap_or(Projection::Stopped))
}
