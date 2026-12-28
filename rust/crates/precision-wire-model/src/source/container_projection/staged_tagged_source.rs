use super::tag_decoder::TagDecoder;
use std::error::Error;
use std::ops::ControlFlow;

use super::tag_acquisition::{TagAcquisition, TagSelection};
use crate::traversal::root_protocol::try_root_protocol_with_context;
use crate::{
    BufferedSource, Projection, SourceContext, SourceContract, SourceNode, SourceShape,
    SourceShapeError, SourceValue, TaggedSourceError,
};

/// Acquires ordinary content in input order while converting the tag at its occurrence.
///
/// # Errors
/// Original tag, acquisition, shape or checked producer failure.
pub fn acquire_tagged_source<Tag, E: Error + 'static>(
    source: SourceNode<'_>,
    name: &'static str,
    decode: &mut impl FnMut(&dyn SourceValue) -> Result<ControlFlow<(), Tag>, E>,
    visitor: &mut dyn for<'scope> FnMut(&Tag, BufferedSource<'scope>) -> ControlFlow<()>,
) -> Result<Projection, TaggedSourceError<E>> {
    tagged_source(source, name, SourceContract::Direct, decode, visitor)
}

/// Selects a tag from content already acquired by its enclosing decoder.
///
/// # Errors
/// Original tag, shape or checked producer failure.
pub fn with_buffered_tagged_source<Tag, E: Error + 'static>(
    source: BufferedSource<'_>,
    name: &'static str,
    decode: &mut impl FnMut(&dyn SourceValue) -> Result<ControlFlow<(), Tag>, E>,
    visitor: &mut dyn for<'scope> FnMut(&Tag, BufferedSource<'scope>) -> ControlFlow<()>,
) -> Result<Projection, TaggedSourceError<E>> {
    tagged_source(
        source.node(),
        name,
        SourceContract::Buffered,
        decode,
        visitor,
    )
}

pub(super) fn select_tag_admitted<'account, Tag, E: Error + 'static>(
    context: &SourceContext<'account>,
    capture: &crate::TypedFailureCapture,
    source: SourceNode<'_>,
    name: &'static str,
    contract: SourceContract,
    decode: TagDecoder<'_, Tag, E>,
    selection: &mut Option<TagAcquisition<'account, Tag>>,
) -> Result<Projection, TaggedSourceError<E>> {
    type Outcome<E> = Result<Projection, TaggedSourceError<E>>;
    let projection = |source| TaggedSourceError::Projection { source };
    let bytes = crate::checked_workspace_size(
        0,
        &[
            super::tagged_walk::caller_bytes::<Tag, E>(source),
            size_of::<Result<TagAcquisition<'account, Tag>, crate::ScratchRefusal>>(),
            size_of::<(
                &SourceContext<'account>,
                &crate::TypedFailureCapture,
                SourceNode<'_>,
                &'static str,
                SourceContract,
            )>(),
            size_of::<&mut dyn FnMut(&dyn SourceValue) -> Result<ControlFlow<(), Tag>, E>>(),
            size_of::<&mut Option<TagAcquisition<'account, Tag>>>(),
            size_of::<Result<ControlFlow<()>, crate::BufferedSourceError>>(),
            size_of::<Result<ControlFlow<(), Tag>, TaggedSourceError<E>>>(),
            size_of::<Result<ControlFlow<()>, TaggedSourceError<E>>>(),
            size_of::<Result<&Tag, TaggedSourceError<E>>>(),
            size_of::<Outcome<E>>(),
            size_of::<Option<Outcome<E>>>(),
            size_of::<Result<ControlFlow<(), Projection>, TaggedSourceError<E>>>(),
        ],
    )
    .map_err(projection)?;
    let acquired = context.with_local_scratch(
        bytes,
        || {
            if contract == SourceContract::Direct {
                let checked = check_direct_container::<E>(source);
                if select_tagged_outcome(capture, checked, ControlFlow::Break(()))?.is_break() {
                    return Ok(Projection::Stopped);
                }
            }
            let selected = TagAcquisition::new(context, name);
            if crate::projection_checkpoint()
                .map_err(projection)?
                .is_break()
            {
                return Ok(Projection::Stopped);
            }
            let mut selected = match selected {
                Ok(selected) => selected,
                Err(source) => {
                    return select_tagged_result(capture, Err(projection(source.into())));
                }
            };
            let walked =
                super::tagged_walk::walk(context, capture, source, name, &mut selected, decode);
            let complete = walked.and_then(|walked| match walked {
                Projection::Completed => selected.finish().map(|_| ControlFlow::Continue(())),
                Projection::Stopped => Ok(ControlFlow::Break(())),
            });
            if select_tagged_outcome(capture, complete, ControlFlow::Break(()))?.is_break() {
                return Ok(Projection::Stopped);
            }
            // The caller admits this destination before selection starts.
            *selection = Some(selected);
            Ok(Projection::Completed)
        },
        projection,
    )?;
    Ok(acquired.continue_value().unwrap_or(Projection::Stopped))
}

pub(super) fn select_tagged_result<E: Error + 'static>(
    capture: &crate::TypedFailureCapture,
    outcome: Result<Projection, TaggedSourceError<E>>,
) -> Result<Projection, TaggedSourceError<E>> {
    select_tagged_outcome(capture, outcome, Projection::Stopped)
}

pub(super) fn select_tagged_outcome<Output, E: Error + 'static>(
    capture: &crate::TypedFailureCapture,
    outcome: Result<Output, TaggedSourceError<E>>,
    stopped: Output,
) -> Result<Output, TaggedSourceError<E>> {
    match outcome {
        Err(source) if capture.owns_stop() => Err(source),
        Err(source) => match capture.capture() {
            Ok(true) => Err(source),
            Ok(false) => Ok(stopped),
            Err(protocol) => {
                let same = match &source {
                    TaggedSourceError::Projection { source } => *source == protocol,
                    TaggedSourceError::Acquisition { source } => {
                        crate::ProjectionError::from(*source) == protocol
                    }
                    _ => false,
                };
                if same {
                    Err(source)
                } else {
                    drop(source);
                    Err(TaggedSourceError::Projection { source: protocol })
                }
            }
        },
        success => success,
    }
}

pub(super) fn select_tag_locally<'selected, Tag, E, Decode, Prepare>(
    context: &SourceContext<'_>,
    capture: &crate::TypedFailureCapture,
    source: SourceNode<'_>,
    name: &'static str,
    contract: SourceContract,
    selection: &'selected mut TagSelection<Tag>,
    prepare: Prepare,
) -> Result<ControlFlow<(), &'selected Tag>, TaggedSourceError<E>>
where
    E: Error + 'static,
    Decode: FnMut(&dyn SourceValue) -> Result<ControlFlow<(), Tag>, E>,
    Prepare: FnOnce() -> Decode,
{
    let projection = |source| TaggedSourceError::Projection { source };
    let bytes = crate::checked_workspace_size(
        0,
        &[
            size_of::<SourceNode<'_>>(),
            size_of::<&'static str>(),
            size_of::<SourceContract>(),
            size_of::<&mut TagSelection<Tag>>(),
            size_of::<Prepare>().max(size_of::<Decode>()),
            size_of::<&mut dyn FnMut(&dyn SourceValue) -> Result<ControlFlow<(), Tag>, E>>(),
            size_of::<Result<Projection, TaggedSourceError<E>>>(),
            size_of::<Result<ControlFlow<(), Tag>, TaggedSourceError<E>>>(),
            size_of::<Result<&Tag, TaggedSourceError<E>>>(),
            size_of::<Result<ControlFlow<(), ControlFlow<(), &Tag>>, TaggedSourceError<E>>>(),
        ],
    )
    .map_err(projection)?;
    let selected = context.with_local_scratch(
        bytes,
        move || {
            let selection = selection;
            let checkpoint = context
                .require_local_source_checkpoint()
                .map_err(projection);
            if select_tagged_outcome(capture, checkpoint, ControlFlow::Break(()))?.is_break() {
                return Ok(ControlFlow::Break(()));
            }
            if contract == SourceContract::Direct {
                let bytes = crate::checked_workspace_size(
                    0,
                    &[
                        size_of::<Result<ControlFlow<()>, crate::BufferedSourceError>>(),
                        size_of::<Result<ControlFlow<()>, TaggedSourceError<E>>>(),
                        size_of::<Result<ControlFlow<(), ControlFlow<()>>, TaggedSourceError<E>>>(),
                    ],
                )
                .map_err(projection)?;
                let checked = context.with_local_scratch(
                    bytes,
                    || {
                        let proposed = check_container(source)
                            .map_err(|source| TaggedSourceError::Acquisition { source });
                        select_tagged_outcome(capture, proposed, ControlFlow::Break(()))
                    },
                    projection,
                );
                let checked = select_tagged_outcome(capture, checked, ControlFlow::Break(()))?;
                if !matches!(checked, ControlFlow::Continue(ControlFlow::Continue(()))) {
                    return Ok(ControlFlow::Break(()));
                }
            }
            let mut decode = prepare();
            let walked = super::tagged_walk::walk_locally(
                context,
                capture,
                source,
                name,
                selection,
                &mut decode,
            );
            let outcome = match walked {
                Ok(Projection::Completed) => selection.finish().map(ControlFlow::Continue),
                Ok(Projection::Stopped) => Ok(ControlFlow::Break(())),
                Err(source) => Err(source),
            };
            select_tagged_outcome(capture, outcome, ControlFlow::Break(()))
        },
        projection,
    )?;
    Ok(selected.continue_value().unwrap_or(ControlFlow::Break(())))
}

pub(super) fn deliver_tagged_locally<Tag, E, Visit, Prepare>(
    context: &SourceContext<'_>,
    capture: &crate::TypedFailureCapture,
    source: SourceNode<'_>,
    name: &'static str,
    tag: &Tag,
    prepare: Prepare,
) -> Result<Projection, TaggedSourceError<E>>
where
    E: Error + 'static,
    Visit: for<'scope> FnMut(&Tag, BufferedSource<'scope>) -> ControlFlow<()>,
    Prepare: FnOnce() -> Visit,
{
    let projection = |source| TaggedSourceError::Projection { source };
    // Completion first converts the payload outcome. Only its selected
    // result then passes through the local scratch continuation.
    let selection = size_of::<Result<ControlFlow<()>, PayloadDeliveryError>>()
        .max(size_of::<Result<bool, crate::ProjectionError>>());
    let payload_reply = crate::checked_workspace_size(
        0,
        &[
            selection,
            size_of::<Result<Projection, TaggedSourceError<E>>>(),
        ],
    )
    .map_err(projection)?;
    let outer_reply = size_of::<Result<ControlFlow<(), Projection>, TaggedSourceError<E>>>() as u64;
    let bytes = crate::checked_workspace_size(
        payload_reply.max(outer_reply),
        &[
            size_of::<(&SourceContext<'_>, SourceNode<'_>, &'static str, &Tag)>(),
            size_of::<(&Tag, &mut Visit)>(),
            size_of::<Prepare>().max(size_of::<Visit>()),
            size_of::<BufferedSource<'_>>(),
            size_of::<SourceNode<'_>>(),
            size_of::<Option<ControlFlow<()>>>(),
        ],
    )
    .map_err(projection)?;
    let projected = context.with_local_scratch(
        bytes,
        || {
            if context
                .require_local_source_checkpoint()
                .map_err(crate::traversal::root_scope::record_fault)
                .map_err(projection)?
                .is_break()
            {
                return Ok(Projection::Stopped);
            }
            let mut visitor = prepare();
            let mut consumed = None;
            let mut consume = |node: SourceNode<'_>| {
                let flow = match context.require_local_source_checkpoint() {
                    Ok(ControlFlow::Continue(())) => visitor(tag, BufferedSource::new(node)),
                    Ok(ControlFlow::Break(())) => ControlFlow::Break(()),
                    Err(source) => {
                        crate::traversal::root_scope::record_fault(source);
                        ControlFlow::Break(())
                    }
                };
                consumed = Some(flow);
                flow
            };
            let outcome = deliver_payload(Some(context), source, name, true, &mut consume);
            select_tagged_result(capture, finish_payload(outcome, consumed))
        },
        projection,
    )?;
    Ok(match projected {
        ControlFlow::Continue(projected) => projected,
        ControlFlow::Break(()) => Projection::Stopped,
    })
}

fn finish_payload<E: Error + 'static>(
    outcome: Result<ControlFlow<()>, PayloadDeliveryError>,
    consumed: Option<ControlFlow<()>>,
) -> Result<Projection, TaggedSourceError<E>> {
    use crate::ProjectionError;

    let checkpoint = crate::projection_checkpoint()
        .map_err(|source| TaggedSourceError::Projection { source })?;
    if checkpoint.is_break() {
        return Ok(Projection::Stopped);
    }
    let produced = outcome?;
    match (produced, consumed) {
        (ControlFlow::Continue(()), Some(ControlFlow::Continue(()))) => Ok(Projection::Completed),
        (ControlFlow::Break(()), Some(ControlFlow::Break(()))) => Ok(Projection::Stopped),
        (ControlFlow::Continue(()), Some(ControlFlow::Break(()))) => {
            Err(ProjectionError::ContinueAfterStop)
        }
        (ControlFlow::Continue(()), None) => Err(ProjectionError::ZeroRoot),
        (ControlFlow::Break(()), _) => Err(ProjectionError::ProducerStopped),
    }
    .map_err(|source| TaggedSourceError::Projection {
        source: crate::traversal::root_scope::record_fault(source),
    })
}

fn check_container(source: SourceNode<'_>) -> Result<ControlFlow<()>, crate::BufferedSourceError> {
    match source {
        SourceNode::Object(object) => object.provider().check_buffered_container(),
        SourceNode::Sequence(sequence) => sequence.provider().check_buffered_container(),
        _ => Ok(ControlFlow::Continue(())),
    }
}

fn check_direct_container<E: Error + 'static>(
    source: SourceNode<'_>,
) -> Result<ControlFlow<()>, TaggedSourceError<E>> {
    let checked =
        check_container(source).map_err(|source| TaggedSourceError::Acquisition { source })?;
    if crate::projection_checkpoint()
        .map_err(|source| TaggedSourceError::Projection { source })?
        .is_break()
    {
        return Ok(ControlFlow::Break(()));
    }
    Ok(checked)
}

// Tag conversion ends before either delivery path starts.
enum PayloadDeliveryError {
    Acquisition(crate::BufferedSourceError),
    Shape(SourceShapeError),
}

impl<E: Error + 'static> From<PayloadDeliveryError> for TaggedSourceError<E> {
    fn from(source: PayloadDeliveryError) -> Self {
        match source {
            PayloadDeliveryError::Acquisition(source) => Self::Acquisition { source },
            PayloadDeliveryError::Shape(source) => Self::Shape(source),
        }
    }
}

fn deliver_payload(
    context: Option<&SourceContext<'_>>,
    source: SourceNode<'_>,
    name: &'static str,
    acquired_payload: bool,
    consume: &mut crate::SourceVisitor<'_>,
) -> Result<ControlFlow<()>, PayloadDeliveryError> {
    match source {
        SourceNode::Object(object) => super::buffered_container::buffered_filtered_source_root(
            context,
            object,
            name,
            acquired_payload,
            consume,
        ),
        SourceNode::Sequence(sequence) => super::buffered_container::buffered_sequence_tail_root(
            context,
            sequence,
            acquired_payload,
            consume,
        ),
        source => {
            return Err(PayloadDeliveryError::Shape(
                SourceShapeError::MismatchChoices {
                    expected: &[SourceShape::Object, SourceShape::Sequence],
                    found: source.shape(),
                },
            ));
        }
    }
    .map_err(PayloadDeliveryError::Acquisition)
}

pub(super) fn deliver_tagged_admitted<Tag, E: Error + 'static>(
    context: &SourceContext<'_>,
    capture: &crate::TypedFailureCapture,
    source: SourceNode<'_>,
    name: &'static str,
    tag: &Tag,
    visitor: &mut dyn for<'scope> FnMut(&Tag, BufferedSource<'scope>) -> ControlFlow<()>,
) -> Result<Projection, TaggedSourceError<E>> {
    let projection = |source| TaggedSourceError::Projection { source };
    let bytes = crate::checked_workspace_size(
        0,
        &[
            size_of::<(
                &SourceContext<'_>,
                &crate::TypedFailureCapture,
                SourceNode<'_>,
                &'static str,
                &Tag,
            )>(),
            size_of::<(
                &Tag,
                &mut dyn for<'scope> FnMut(&Tag, BufferedSource<'scope>) -> ControlFlow<()>,
            )>(),
            size_of::<BufferedSource<'_>>(),
            size_of::<SourceNode<'_>>(),
            size_of::<Option<ControlFlow<()>>>(),
            size_of::<crate::ScratchGrant<'_>>(),
            size_of::<Result<crate::ScratchGrant<'_>, crate::ProjectionError>>(),
            size_of::<Result<ControlFlow<()>, PayloadDeliveryError>>(),
            size_of::<Result<Projection, TaggedSourceError<E>>>(),
        ],
    )
    .map_err(projection)?;
    let grant = context
        .reserve(1, bytes)
        .map_err(|source| crate::traversal::root_scope::record_fault(source.into()));
    if crate::projection_checkpoint()
        .map_err(projection)?
        .is_break()
    {
        return Ok(Projection::Stopped);
    }
    let _grant = grant.map_err(projection)?;
    let mut consumed = None;
    let mut consume = |node: SourceNode<'_>| {
        if !matches!(
            crate::projection_checkpoint(),
            Ok(ControlFlow::Continue(()))
        ) {
            return ControlFlow::Break(());
        }
        let flow = visitor(tag, BufferedSource::new(node));
        consumed = Some(flow);
        flow
    };
    let outcome = deliver_payload(Some(context), source, name, false, &mut consume);
    select_tagged_result(capture, finish_payload(outcome, consumed))
}

fn deliver_tagged<Tag, E: Error + 'static>(
    source: SourceNode<'_>,
    name: &'static str,
    tag: &Tag,
    visitor: &mut dyn for<'scope> FnMut(&Tag, BufferedSource<'scope>) -> ControlFlow<()>,
) -> Result<Projection, TaggedSourceError<E>> {
    let projection = |source| TaggedSourceError::Projection { source };
    try_root_protocol_with_context(None, |deliver| {
        let mut consume =
            |node: SourceNode<'_>| deliver(&mut || visitor(tag, BufferedSource::new(node)));
        deliver_payload(None, source, name, false, &mut consume)
    })
    .map_err(projection)?
    .map_err(TaggedSourceError::from)
}

fn tagged_source<Tag, E: Error + 'static>(
    source: SourceNode<'_>,
    name: &'static str,
    contract: SourceContract,
    decode: &mut impl FnMut(&dyn SourceValue) -> Result<ControlFlow<(), Tag>, E>,
    visitor: &mut dyn for<'scope> FnMut(&Tag, BufferedSource<'scope>) -> ControlFlow<()>,
) -> Result<Projection, TaggedSourceError<E>> {
    if crate::projection_checkpoint()
        .map_err(|source| TaggedSourceError::Projection { source })?
        .is_break()
    {
        return Ok(Projection::Stopped);
    }
    if contract == SourceContract::Direct && check_direct_container::<E>(source)?.is_break() {
        return Ok(Projection::Stopped);
    }
    let mut selected = TagSelection::new(name);
    let projected = match source {
        SourceNode::Object(object) => {
            crate::source::occurrence_visitation::source_members_operation(
                None,
                object,
                &mut |key, value| match key.try_equals(name) {
                    Ok(ControlFlow::Continue(is_tag)) => {
                        selected.visit(None, is_tag, &value, decode)
                    }
                    Ok(ControlFlow::Break(())) => Ok(ControlFlow::Break(())),
                    Err(source) => Err(TaggedSourceError::Projection { source }),
                },
            )?
        }
        SourceNode::Sequence(sequence) => {
            let mut first = true;
            crate::source::occurrence_visitation::source_elements_operation(
                None,
                sequence,
                &mut |value| {
                    let is_tag = first;
                    first = false;
                    selected.visit(None, is_tag, &value, decode)
                },
            )?
        }
        source => {
            return Err(SourceShapeError::MismatchChoices {
                expected: &[SourceShape::Object, SourceShape::Sequence],
                found: source.shape(),
            }
            .into());
        }
    };
    if projected == Projection::Stopped {
        return Ok(Projection::Stopped);
    }
    deliver_tagged(source, name, selected.finish()?, visitor)
}
