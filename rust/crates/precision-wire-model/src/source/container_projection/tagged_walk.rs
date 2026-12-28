use super::tag_decoder::TagDecoder;
use std::error::Error;
use std::ops::ControlFlow;

use super::tag_acquisition::{TagAcquisition, TagSelection};
use crate::{
    CollectionSourceError, DeclaredSourceMember, IndexedElementPreparation,
    IndexedMemberPreparation, ObjectModelError, Projection, SourceContext, SourceNode,
    SourceOccurrence, SourceShape, SourceShapeError, TaggedSourceError, TypedFailureCapture,
    WireText, visit_declared_members,
};

struct WalkState<'state, 'account, Tag, E: Error + 'static> {
    context: &'state SourceContext<'account>,
    name: &'static str,
    selection: &'state mut TagSelection<Tag>,
    decode: TagDecoder<'state, Tag, E>,
    failure: &'state mut Option<ObjectModelError<TaggedSourceError<E>>>,
    first: bool,
}

pub(super) fn caller_bytes<Tag, E: Error + 'static>(source: SourceNode<'_>) -> usize {
    let common = size_of::<Option<ObjectModelError<TaggedSourceError<E>>>>()
        .saturating_add(size_of::<Result<Projection, crate::ProjectionError>>())
        .saturating_add(size_of::<Result<Projection, TaggedSourceError<E>>>());
    if matches!(source, SourceNode::Object(object) if object.can_step_members()) {
        return common
            .saturating_add(size_of::<WalkState<'_, '_, Tag, E>>())
            .saturating_add(size_of::<
                Result<Projection, ObjectModelError<TaggedSourceError<E>>>,
            >());
    }
    let member = size_of::<
        Result<
            ControlFlow<
                (),
                IndexedMemberPreparation<
                    '_,
                    '_,
                    '_,
                    WalkState<'_, '_, Tag, E>,
                    TaggedSourceError<E>,
                >,
            >,
            ObjectModelError<TaggedSourceError<E>>,
        >,
    >();
    let element = size_of::<
        Result<
            ControlFlow<
                (),
                IndexedElementPreparation<
                    '_,
                    '_,
                    '_,
                    WalkState<'_, '_, Tag, E>,
                    TaggedSourceError<E>,
                >,
            >,
            ObjectModelError<TaggedSourceError<E>>,
        >,
    >();
    member.max(element).saturating_add(common)
}

fn member<Tag, E: Error + 'static>(
    state: &mut WalkState<'_, '_, Tag, E>,
    name: WireText<'_>,
    occurrence: SourceOccurrence<'_>,
) -> Result<ControlFlow<()>, TaggedSourceError<E>> {
    let is_tag = match name
        .try_equals_in(state.name, state.context)
        .map_err(|source| TaggedSourceError::Projection { source })?
    {
        ControlFlow::Continue(is_tag) => is_tag,
        ControlFlow::Break(()) => return Ok(ControlFlow::Break(())),
    };
    state
        .selection
        .visit(Some(state.context), is_tag, &occurrence, state.decode)
}

fn element<Tag, E: Error + 'static>(
    state: &mut WalkState<'_, '_, Tag, E>,
    occurrence: SourceOccurrence<'_>,
) -> Result<ControlFlow<()>, TaggedSourceError<E>> {
    let is_tag = state.first;
    state.first = false;
    state
        .selection
        .visit(Some(state.context), is_tag, &occurrence, state.decode)
}

fn declared_member<Tag, E: Error + 'static>(
    state: &mut WalkState<'_, '_, Tag, E>,
    member: DeclaredSourceMember,
    occurrence: SourceOccurrence<'_>,
) -> Result<ControlFlow<()>, TaggedSourceError<E>> {
    state.selection.visit(
        Some(state.context),
        matches!(member, DeclaredSourceMember::Known(_)),
        &occurrence,
        state.decode,
    )
}

#[expect(
    clippy::unnecessary_wraps,
    reason = "the walker takes its finish step through this signature"
)]
fn finish<Tag, E: Error + 'static>(
    _: &mut WalkState<'_, '_, Tag, E>,
) -> Result<Projection, ObjectModelError<TaggedSourceError<E>>> {
    Ok(Projection::Completed)
}

fn failure<Tag, E: Error + 'static>(
    state: &mut WalkState<'_, '_, Tag, E>,
    source: ObjectModelError<TaggedSourceError<E>>,
) {
    *state.failure = Some(source);
}

fn indexed_error<E: Error + 'static>(
    source: ObjectModelError<TaggedSourceError<E>>,
) -> TaggedSourceError<E> {
    match source {
        ObjectModelError::Scratch(source) => TaggedSourceError::Projection {
            source: source.into(),
        },
        ObjectModelError::UnreportedTypedFailure => TaggedSourceError::UnreportedTypedFailure,
        ObjectModelError::Shape(source) => TaggedSourceError::Shape(source),
        ObjectModelError::Declaration { source }
        | ObjectModelError::Members(CollectionSourceError::Element { source, .. }) => source,
        ObjectModelError::Projection(source)
        | ObjectModelError::Members(
            CollectionSourceError::Projection { source, .. }
            | CollectionSourceError::Producer(source),
        ) => TaggedSourceError::Projection { source },
    }
}

pub(super) fn walk_locally<Tag, E: Error + 'static>(
    context: &SourceContext<'_>,
    capture: &TypedFailureCapture,
    source: SourceNode<'_>,
    name: &'static str,
    selection: &mut TagSelection<Tag>,
    decode: TagDecoder<'_, Tag, E>,
) -> Result<Projection, TaggedSourceError<E>> {
    let projection = |source| TaggedSourceError::Projection { source };
    let bytes = crate::checked_workspace_size(
        0,
        &[
            size_of::<WalkState<'_, '_, Tag, E>>(),
            size_of::<Option<ObjectModelError<TaggedSourceError<E>>>>(),
            size_of::<Result<Projection, ObjectModelError<TaggedSourceError<E>>>>(),
            size_of::<Result<ControlFlow<(), Projection>, TaggedSourceError<E>>>(),
        ],
    )
    .map_err(projection)?;
    let projected = context.with_local_scratch(
        bytes,
        || {
            let mut selected_failure = None;
            let state = WalkState {
                context,
                name,
                selection,
                decode,
                failure: &mut selected_failure,
                first: true,
            };
            let outcome = match source {
                SourceNode::Object(object) => IndexedMemberPreparation::visit_locally(
                    context,
                    capture,
                    object,
                    state,
                    member::<Tag, E>,
                    finish::<Tag, E>,
                    failure::<Tag, E>,
                    ObjectModelError::Projection,
                ),
                SourceNode::Sequence(sequence) => IndexedElementPreparation::visit_locally(
                    context,
                    capture,
                    sequence,
                    state,
                    element::<Tag, E>,
                    finish::<Tag, E>,
                    failure::<Tag, E>,
                    ObjectModelError::Projection,
                ),
                source => {
                    return super::staged_tagged_source::select_tagged_result(
                        capture,
                        Err(SourceShapeError::MismatchChoices {
                            expected: &[SourceShape::Object, SourceShape::Sequence],
                            found: source.shape(),
                        }
                        .into()),
                    );
                }
            };
            let selected = selected_failure.map_or(outcome, Err).map_err(indexed_error);
            super::staged_tagged_source::select_tagged_result(capture, selected)
        },
        projection,
    )?;
    Ok(match projected {
        ControlFlow::Continue(projected) => projected,
        ControlFlow::Break(()) => Projection::Stopped,
    })
}

pub(super) fn walk<'account, Tag, E: Error + 'static>(
    context: &SourceContext<'account>,
    capture: &TypedFailureCapture,
    source: SourceNode<'_>,
    name: &'static str,
    acquisition: &mut TagAcquisition<'account, Tag>,
    decode: TagDecoder<'_, Tag, E>,
) -> Result<Projection, TaggedSourceError<E>> {
    let mut selected_failure = None;
    let outcome = match source {
        SourceNode::Object(object) if object.can_step_members() => {
            let mut state = WalkState {
                context,
                name,
                selection: acquisition.selection_mut(),
                decode,
                failure: &mut selected_failure,
                first: true,
            };
            let walked = visit_declared_members(
                context,
                capture,
                object,
                &mut state,
                &[name],
                declared_member::<Tag, E>,
                finish::<Tag, E>,
                failure::<Tag, E>,
                |source| TaggedSourceError::Projection { source },
            );
            return selected_failure.map_or(walked, Err).map_err(indexed_error);
        }
        SourceNode::Object(object) => {
            let ControlFlow::Continue(preparation) =
                IndexedMemberPreparation::new(context, capture).map_err(indexed_error)?
            else {
                return Ok(Projection::Stopped);
            };
            let state = WalkState {
                context,
                name,
                selection: acquisition.selection_mut(),
                decode,
                failure: &mut selected_failure,
                first: true,
            };
            preparation.visit(
                object,
                state,
                member::<Tag, E>,
                finish::<Tag, E>,
                failure::<Tag, E>,
            )
        }
        SourceNode::Sequence(sequence) => {
            let ControlFlow::Continue(preparation) =
                IndexedElementPreparation::new(context, capture).map_err(indexed_error)?
            else {
                return Ok(Projection::Stopped);
            };
            let state = WalkState {
                context,
                name,
                selection: acquisition.selection_mut(),
                decode,
                failure: &mut selected_failure,
                first: true,
            };
            preparation.visit(
                sequence,
                state,
                element::<Tag, E>,
                finish::<Tag, E>,
                failure::<Tag, E>,
            )
        }
        source => {
            return Err(SourceShapeError::MismatchChoices {
                expected: &[SourceShape::Object, SourceShape::Sequence],
                found: source.shape(),
            }
            .into());
        }
    };
    if let Some(source) = selected_failure {
        return Err(indexed_error(source));
    }
    outcome.map_err(|source| TaggedSourceError::Projection { source })
}
