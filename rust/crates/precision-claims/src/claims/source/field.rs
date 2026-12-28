use std::{error::Error, ops::ControlFlow};

use precision_wire_model::{
    CollectionSourceError, ModelOperation, ModelProjectionError, ModelVisitError, Projection,
    ProjectionError, ScratchGrant, SourceConstruction, SourceContext, SourceContract,
    SourceFieldVisitError, SourceModel, SourceNode, SourceOccurrence, SourceShape,
    SourceShapeError, construct_model_value, visit_source_element_occurrences_in,
    visit_source_field_occurrences_in_with_capture,
};

use super::error::{ContentProjectionError, FieldValueError};

mod model_visit;

struct FieldDiagnosticState<'a> {
    capture: &'a precision_wire_model::TypedFailureCapture,
    failure: &'a std::cell::RefCell<Option<ContentProjectionError>>,
}

fn select_field_preparation(
    state: &mut FieldDiagnosticState<'_>,
    source: precision_wire_model::SourceDiagnosticPreparationError,
) {
    state.capture.retain_failure(
        state.failure,
        || ContentProjectionError::DiagnosticPreparation(source),
        ContentProjectionError::Projection,
    );
}

fn check_field_preparation(state: &mut FieldDiagnosticState<'_>) -> ControlFlow<()> {
    match precision_wire_model::projection_checkpoint() {
        Ok(flow) => flow,
        Err(source) => {
            state.capture.retain_failure(
                state.failure,
                || ContentProjectionError::Projection(source),
                ContentProjectionError::Projection,
            );
            ControlFlow::Break(())
        }
    }
}

pub(super) fn visit_field_failure<E: Error + 'static>(
    source: &mut SourceFieldVisitError<FieldValueError<E>>,
    visitor: &mut precision_wire_model::SourceDiagnosticVisitor<'_>,
) -> Result<ControlFlow<()>, precision_wire_model::SourceDiagnosticFinalizationError> {
    source.visit_diagnostics(FieldValueError::visit_diagnostics, visitor)
}

#[expect(
    clippy::expect_used,
    reason = "the diagnostic is taken once, by the failure that selects it"
)]
pub(super) fn with_prepared_content_failure<E, T>(
    context: &SourceContext<'_>,
    field: &'static str,
    inspect: fn(&E) -> precision_wire_model::SourceFailureClass,
    traversal: precision_wire_model::SourceDiagnosticTraversal<E>,
    operation: impl FnOnce() -> Result<ControlFlow<(), T>, E>,
) -> Result<ControlFlow<(), T>, ContentProjectionError>
where
    E: Error + Send + Sync + 'static,
{
    if precision_wire_model::projection_checkpoint()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    precision_wire_model::with_typed_failure_scope(|capture| {
        type Preparation<E> = precision_wire_model::SourceDiagnosticPreparation<E>;
        let receiving = precision_wire_model::checked_workspace_size(
            0,
            &[
                size_of::<Option<Preparation<E>>>(),
                size_of::<ScratchGrant<'_>>(),
                size_of_val(&operation),
                size_of::<fn(&E) -> precision_wire_model::SourceFailureClass>(),
                size_of::<Result<ControlFlow<(), T>, E>>()
                    .max(size_of::<Result<ControlFlow<(), T>, ContentProjectionError>>()),
            ],
        )?;
        let receiving = context.reserve(1, receiving);
        if precision_wire_model::projection_checkpoint()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let receiving = receiving?;
        let mut preparation = {
            let bytes = precision_wire_model::checked_workspace_size(
                Preparation::<E>::prepare_workspace_bytes::<FieldDiagnosticState<'_>>()?,
                &[
                    size_of::<ScratchGrant<'_>>(),
                    size_of::<std::cell::RefCell<Option<ContentProjectionError>>>(),
                ],
            )?;
            let _bootstrap = context.reserve(1, bytes)?;
            let failure = std::cell::RefCell::new(None);
            let mut state = FieldDiagnosticState {
                capture,
                failure: &failure,
            };
            let Some(preparation) = Preparation::<E>::prepare_with(
                context,
                traversal,
                &mut state,
                select_field_preparation,
                check_field_preparation,
            ) else {
                return match failure.into_inner() {
                    Some(source) => Err(source),
                    None => Ok(ControlFlow::Break(())),
                };
            };
            if check_field_preparation(&mut state).is_break() {
                return match failure.into_inner() {
                    Some(source) => Err(source),
                    None => Ok(ControlFlow::Break(())),
                };
            }
            Some(preparation)
        };
        // The prepared holder retains its provider custody after setup releases its scratch.
        if precision_wire_model::projection_checkpoint()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let outcome = match operation() {
            Ok(outcome) => Ok(outcome),
            Err(source) => match capture.capture() {
                Ok(true) => Err(ContentProjectionError::classified_prepared_field(
                    field,
                    source,
                    inspect,
                    preparation.take().expect("prepared content diagnostic"),
                )),
                Ok(false) => Ok(ControlFlow::Break(())),
                Err(source) => Err(ContentProjectionError::Projection(source)),
            },
        };
        drop(preparation);
        drop(receiving);
        match outcome {
            Err(source) => Err(source),
            Ok(value) => match precision_wire_model::projection_checkpoint()? {
                ControlFlow::Continue(()) => Ok(value),
                ControlFlow::Break(()) => Ok(ControlFlow::Break(())),
            },
        }
    })
    .map_err(|error| match error {
        precision_wire_model::TypedFailureBoundaryError::Operation(source) => source,
        precision_wire_model::TypedFailureBoundaryError::Unreported => {
            ContentProjectionError::UnreportedTypedFailure
        }
    })
}

/// Consumes a present field while leaving its absence to the declaration default.
pub(super) fn with_present_field<T>(
    context: &SourceContext<'_>,
    source: SourceNode<'_>,
    field: &'static str,
    position: usize,
    mut read: impl FnMut(SourceNode<'_>) -> Result<ControlFlow<(), T>, ContentProjectionError>,
) -> Result<ControlFlow<(), Option<T>>, ContentProjectionError> {
    read_selected_field(
        context,
        source,
        field,
        position,
        ContentProjectionError::classify,
        ContentProjectionError::visit_diagnostics,
        |_, node| read(node),
    )
}

/// Consumes a typed field through its original entrance and caller-failure scope.
pub(super) fn with_model_field<Model>(
    context: &SourceContext<'_>,
    source: SourceNode<'_>,
    field: &'static str,
    position: usize,
    mut consume: impl FnMut(
        &dyn precision_wire_model::WireValue,
    ) -> Result<ControlFlow<()>, ContentProjectionError>,
) -> Result<Projection, ContentProjectionError>
where
    Model: SourceModel,
    Model::Error: Send + Sync,
{
    if precision_wire_model::projection_checkpoint()?.is_break() {
        return Ok(Projection::Stopped);
    }
    let _memory = context.reserve(
        1,
        (std::mem::size_of::<Option<ContentProjectionError>>()
            + std::mem::size_of::<Option<ProjectionError>>()
            + std::mem::size_of::<Result<Projection, ModelProjectionError<Model::Error>>>()
            + std::mem::size_of::<ScratchGrant<'_>>()) as u64,
    )?;
    // TODO: Admit the selected-field callback and its returned model result before construction.
    match read_selected_field(
        context,
        source,
        field,
        position,
        classify_model_visit::<Model>,
        visit_model_visit::<Model>,
        |occurrence, _| {
            model_visit::visit::<Model>(context, &occurrence, &mut consume).map(|outcome| {
                match outcome {
                    Projection::Completed => ControlFlow::Continue(outcome),
                    Projection::Stopped => ControlFlow::Break(()),
                }
            })
        },
    )? {
        ControlFlow::Break(()) => Ok(Projection::Stopped),
        ControlFlow::Continue(selected) => {
            selected.ok_or(ContentProjectionError::MissingField { field })
        }
    }
}

/// Consumes typed sequence elements under their original scoped occurrence authority.
pub(super) fn visit_models<T>(
    context: &SourceContext<'_>,
    source: SourceNode<'_>,
    field: &'static str,
    visitor: &mut dyn FnMut(T) -> Result<ControlFlow<()>, ContentProjectionError>,
) -> Result<Projection, ContentProjectionError>
where
    T: SourceConstruction<Value = T>,
    <T as SourceModel>::Error: Send + Sync,
{
    if precision_wire_model::projection_checkpoint()?.is_break() {
        return Ok(Projection::Stopped);
    }
    let SourceNode::Sequence(sequence) = source else {
        return Err(SourceShapeError::Mismatch {
            expected: SourceShape::Sequence,
            found: source.shape(),
        }
        .into());
    };
    let _memory = context.reserve(
        1,
        (std::mem::size_of::<T>()
            + std::mem::size_of::<
                Result<
                    Projection,
                    CollectionSourceError<
                        ModelVisitError<<T as SourceModel>::Error, ContentProjectionError>,
                    >,
                >,
            >()
            + std::mem::size_of::<ScratchGrant<'_>>()) as u64,
    )?;
    let outcome = with_prepared_content_failure(
        context,
        field,
        |source| {
            source.classify(|failure| match failure {
                ModelVisitError::Model(source) => source.classify(T::classify_source_failure),
                ModelVisitError::Visitor { source } => source.classify(),
            })
        },
        visit_models_failure::<T>,
        || {
            visit_source_element_occurrences_in(context, sequence, &mut |occurrence, _| {
                let ControlFlow::Continue(value) =
                    construct_model_value::<T, _>(context, &occurrence)
                        .map_err(ModelVisitError::Model)?
                else {
                    return Ok(ControlFlow::Break(()));
                };
                visitor(value).map_err(|source| ModelVisitError::Visitor { source })
            })
            .map(ControlFlow::from)
        },
    )?;
    Ok(outcome.into())
}

/// Preserves one typed field consumer failure through the existing occurrence owner.
pub(super) fn with_field_result<T>(
    context: &SourceContext<'_>,
    source: SourceNode<'_>,
    field: &'static str,
    position: usize,
    read: impl FnMut(SourceNode<'_>) -> Result<ControlFlow<(), T>, ContentProjectionError>,
) -> Result<ControlFlow<(), T>, ContentProjectionError> {
    with_selected_field_result(
        context,
        source,
        field,
        position,
        ContentProjectionError::classify,
        ContentProjectionError::visit_diagnostics,
        read,
    )
}

/// Preserves a content failure through the original field occurrence.
pub(super) fn with_content_field_result<T>(
    context: &SourceContext<'_>,
    source: SourceNode<'_>,
    field: &'static str,
    position: usize,
    read: impl FnMut(SourceNode<'_>) -> Result<ControlFlow<(), T>, ContentProjectionError>,
) -> Result<ControlFlow<(), T>, ContentProjectionError> {
    with_selected_field_result(
        context,
        source,
        field,
        position,
        ContentProjectionError::classify,
        ContentProjectionError::visit_diagnostics,
        read,
    )
}

pub(super) fn with_selected_field_result<T, Failure: Error + Send + Sync + 'static>(
    context: &SourceContext<'_>,
    source: SourceNode<'_>,
    field: &'static str,
    position: usize,
    inspect: fn(&Failure) -> precision_wire_model::SourceFailureClass,
    traversal: precision_wire_model::SourceDiagnosticTraversal<Failure>,
    mut read: impl FnMut(SourceNode<'_>) -> Result<ControlFlow<(), T>, Failure>,
) -> Result<ControlFlow<(), T>, ContentProjectionError> {
    match read_selected_field(
        context,
        source,
        field,
        position,
        inspect,
        traversal,
        |_, node| read(node),
    )? {
        ControlFlow::Break(()) => Ok(ControlFlow::Break(())),
        ControlFlow::Continue(selected) => selected
            .map(ControlFlow::Continue)
            .ok_or(ContentProjectionError::MissingField { field }),
    }
}

/// Consumes an optional source field within its original callback.
pub(super) fn with_optional_field<T>(
    context: &SourceContext<'_>,
    source: SourceNode<'_>,
    field: &'static str,
    position: usize,
    mut read: impl FnMut(SourceNode<'_>) -> Result<ControlFlow<(), T>, ContentProjectionError>,
) -> Result<ControlFlow<(), Option<T>>, ContentProjectionError> {
    Ok(read_selected_field(
        context,
        source,
        field,
        position,
        ContentProjectionError::classify,
        ContentProjectionError::visit_diagnostics,
        |_, node| {
            if matches!(node, SourceNode::Null) {
                Ok(ControlFlow::Continue(None))
            } else {
                read(node).map(|value| value.map_continue(Some))
            }
        },
    )?
    .map_continue(Option::flatten))
}

/// Constructs one validated field within its original occurrence.
pub(super) fn read_field<T>(
    context: &SourceContext<'_>,
    source: SourceNode<'_>,
    field: &'static str,
    position: usize,
) -> Result<ControlFlow<(), T>, ContentProjectionError>
where
    T: SourceConstruction<Value = T>,
    <T as SourceModel>::Error: Send + Sync,
{
    match read_selected_field(
        context,
        source,
        field,
        position,
        |source: &ModelProjectionError<T::Error>| source.classify(T::classify_source_failure),
        visit_model_projection::<T>,
        |occurrence, _| construct_model_value::<T, _>(context, &occurrence),
    )? {
        ControlFlow::Break(()) => Ok(ControlFlow::Break(())),
        ControlFlow::Continue(selected) => selected
            .map(ControlFlow::Continue)
            .ok_or(ContentProjectionError::MissingField { field }),
    }
}

/// Constructs a direct model from the node already delivered by a checked immutable field.
/// The field visitor still selects the original indexed model or producer failure.
pub(super) fn read_stored_direct_field<T>(
    context: &SourceContext<'_>,
    source: SourceNode<'_>,
    field: &'static str,
    position: usize,
) -> Result<ControlFlow<(), T>, ContentProjectionError>
where
    T: SourceConstruction<Value = T>,
    T::Error: Send + Sync,
{
    const {
        assert!(matches!(T::SOURCE_CONTRACT, SourceContract::Direct));
        assert!(!T::INHERITS_BUFFERED_OPERATION);
    }
    let bytes = const {
        precision_wire_model::checked_workspace_size(
            0,
            &[
                size_of::<ModelOperation<'_, '_, '_, T::Error>>(),
                size_of::<ModelOperation<'_, '_, '_, ModelProjectionError<T::Error>>>(),
                size_of::<Option<precision_wire_model::TypedFailureCapture>>(),
                size_of::<Option<(&SourceContext<'_>, SourceNode<'_>)>>(),
                size_of::<Result<ControlFlow<(), T>, T::Error>>(),
                size_of::<Option<Result<ControlFlow<(), T>, ModelProjectionError<T::Error>>>>(),
                size_of::<
                    Result<ControlFlow<(), ControlFlow<(), T>>, ModelProjectionError<T::Error>>,
                >(),
            ],
        )
    }?;
    let value = read_selected_field(
        context,
        source,
        field,
        position,
        |source: &ModelProjectionError<T::Error>| source.classify(T::classify_source_failure),
        visit_model_projection::<T>,
        |_, node| {
            ModelOperation::raw(context).with_local_construction(
                bytes,
                |_| {
                    if context.checkpoint()?.is_break() {
                        return Ok(ControlFlow::Break(()));
                    }
                    T::construct_direct(&ModelOperation::raw(context), node)
                        .map_err(|source| ModelProjectionError::Domain { source })
                },
                ModelProjectionError::from,
                || ModelProjectionError::Protocol {
                    source: ProjectionError::UnreportedTypedFailure,
                },
            )
        },
    )?;
    match value {
        ControlFlow::Break(()) => Ok(ControlFlow::Break(())),
        ControlFlow::Continue(Some(value)) => Ok(ControlFlow::Continue(value)),
        ControlFlow::Continue(None) => Err(ContentProjectionError::MissingField { field }),
    }
}

/// Consumes one copied model while retaining its actual fixed-result reservation.
pub(super) fn consume_fixed_field<Model>(
    context: &SourceContext<'_>,
    source: SourceNode<'_>,
    field: &'static str,
    position: usize,
    consume: impl FnOnce(Model) -> Result<ControlFlow<()>, ContentProjectionError>,
) -> Result<ControlFlow<()>, ContentProjectionError>
where
    Model: Copy + SourceConstruction<Value = Model>,
    <Model as SourceModel>::Error: Send + Sync,
{
    if precision_wire_model::projection_checkpoint()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let _memory = context.reserve(
        1,
        (std::mem::size_of::<Model>() + std::mem::size_of::<ScratchGrant<'_>>()) as u64,
    )?;
    let ControlFlow::Continue(value) = read_field(context, source, field, position)? else {
        return Ok(ControlFlow::Break(()));
    };
    consume(value)
}

/// Constructs a present optional field without retaining its source authority.
pub(super) fn read_optional_field<T>(
    context: &SourceContext<'_>,
    source: SourceNode<'_>,
    field: &'static str,
    position: usize,
) -> Result<ControlFlow<(), Option<T>>, ContentProjectionError>
where
    T: SourceConstruction<Value = T>,
    <T as SourceModel>::Error: Send + Sync,
{
    Ok(read_selected_field(
        context,
        source,
        field,
        position,
        |source: &ModelProjectionError<T::Error>| source.classify(T::classify_source_failure),
        visit_model_projection::<T>,
        |occurrence, node| {
            if matches!(node, SourceNode::Null) {
                Ok(ControlFlow::Continue(None))
            } else {
                construct_model_value::<T, _>(context, &occurrence)
                    .map(|value| value.map_continue(Some))
            }
        },
    )?
    .map_continue(Option::flatten))
}

#[expect(
    clippy::expect_used,
    reason = "the diagnostic is taken once, by the failure that selects it"
)]
#[expect(
    clippy::too_many_lines,
    reason = "one admission and the releases of its guards stay in one body, where their order reads"
)]
fn read_selected_field<T, E>(
    context: &SourceContext<'_>,
    source: SourceNode<'_>,
    field: &'static str,
    position: usize,
    inspect: fn(&E) -> precision_wire_model::SourceFailureClass,
    traversal: precision_wire_model::SourceDiagnosticTraversal<E>,
    mut read: impl FnMut(SourceOccurrence<'_>, SourceNode<'_>) -> Result<ControlFlow<(), T>, E>,
) -> Result<ControlFlow<(), Option<T>>, ContentProjectionError>
where
    E: Error + Send + Sync + 'static,
{
    type FieldPreparation<E> = precision_wire_model::SourceDiagnosticPreparation<
        SourceFieldVisitError<FieldValueError<E>>,
    >;
    if precision_wire_model::projection_checkpoint()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let result_memory = context.reserve(
        1,
        (std::mem::size_of::<Option<T>>()
            + std::mem::size_of::<Result<Projection, SourceFieldVisitError<FieldValueError<E>>>>()
            + std::mem::size_of::<ScratchGrant<'_>>()) as u64,
    );
    if precision_wire_model::projection_checkpoint()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let result_memory = result_memory?;
    let memory = context.reserve(
        1,
        (std::mem::size_of::<std::cell::RefCell<Option<SourceFieldVisitError<FieldValueError<E>>>>>(
        ) + std::mem::size_of::<Result<ControlFlow<(), T>, E>>()
            + std::mem::size_of::<fn(&E) -> precision_wire_model::SourceFailureClass>()
            + std::mem::size_of::<precision_wire_model::SourceDiagnosticTraversal<E>>()
            + std::mem::size_of::<precision_wire_model::SourceFailureClass>()
            + std::mem::size_of::<precision_wire_model::TypedFailureCapture>()
            + std::mem::size_of::<Option<FieldPreparation<E>>>()
            + std::mem::size_of::<Result<Projection, ContentProjectionError>>()
            + std::mem::size_of::<
                Result<
                    Projection,
                    precision_wire_model::TypedFailureBoundaryError<ContentProjectionError>,
                >,
            >()
            + std::mem::size_of::<ScratchGrant<'_>>()) as u64,
    );
    if precision_wire_model::projection_checkpoint()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let memory = memory?;
    let mut selected = None;
    let outcome = precision_wire_model::with_typed_failure_scope(|capture| {
        let mut preparation = {
            let bootstrap = context.reserve(
                1,
                FieldPreparation::<E>::bootstrap_bytes::<FieldDiagnosticState<'_>>()?,
            )?;
            let failure = std::cell::RefCell::new(None);
            let mut state = FieldDiagnosticState {
                capture,
                failure: &failure,
            };
            let Some(preparation) = FieldPreparation::<E>::prepare_with(
                context,
                visit_field_failure::<E>,
                &mut state,
                select_field_preparation,
                check_field_preparation,
            ) else {
                return match failure.into_inner() {
                    Some(source) => Err(source),
                    None => Ok(Projection::Stopped),
                };
            };
            let preparation = Some(preparation);
            drop(bootstrap);
            if check_field_preparation(&mut state).is_break() {
                return match failure.into_inner() {
                    Some(source) => Err(source),
                    None => Ok(Projection::Stopped),
                };
            }
            preparation
        };
        let callback_failure = std::cell::RefCell::new(None);
        let outcome = visit_source_field_occurrences_in_with_capture(
            context,
            source,
            field,
            position,
            &mut |index, occurrence, node| {
                let failure = if selected.is_some() {
                    FieldValueError::Repeated
                } else {
                    match read(occurrence, node) {
                        Ok(ControlFlow::Continue(value)) => {
                            selected = Some(value);
                            return Ok(ControlFlow::Continue(()));
                        }
                        Ok(ControlFlow::Break(())) => return Ok(ControlFlow::Break(())),
                        Err(source) => FieldValueError::Value { source, traversal },
                    }
                };
                capture.retain_failure(
                    &callback_failure,
                    || {
                        SourceFieldVisitError::Occurrences(CollectionSourceError::Element {
                            index,
                            source: failure,
                        })
                    },
                    |source| {
                        SourceFieldVisitError::Occurrences(CollectionSourceError::Projection {
                            index,
                            source,
                        })
                    },
                );
                Ok(ControlFlow::Break(()))
            },
            capture,
        );
        let outcome = match callback_failure.into_inner() {
            Some(source) => Err(source),
            None => outcome,
        };
        let outcome = match outcome {
            Ok(outcome) => Ok(outcome),
            Err(source) => match if capture.owns_stop() {
                Ok(true)
            } else {
                capture.capture()
            } {
                Ok(true) => Err(ContentProjectionError::classified_prepared_field(
                    field,
                    source,
                    |source| match source {
                        SourceFieldVisitError::Shape(_) => {
                            precision_wire_model::SourceFailureClass::Unknown
                        }
                        SourceFieldVisitError::Occurrences(source) => {
                            source.classify(|failure| match failure {
                                FieldValueError::Repeated => {
                                    precision_wire_model::SourceFailureClass::Unknown
                                }
                                FieldValueError::Value { source, .. } => inspect(source),
                            })
                        }
                    },
                    preparation.take().expect("prepared field diagnostic"),
                )),
                Ok(false) => Ok(Projection::Stopped),
                Err(source) => Err(ContentProjectionError::Projection(source)),
            },
        };
        drop(preparation);
        drop(memory);
        drop(result_memory);
        let checkpoint = precision_wire_model::projection_checkpoint();
        match outcome {
            Err(source) => Err(source),
            Ok(projected) => match checkpoint {
                Ok(ControlFlow::Continue(())) => Ok(projected),
                Ok(ControlFlow::Break(())) => Ok(Projection::Stopped),
                Err(source) => Err(ContentProjectionError::Projection(source)),
            },
        }
    })
    .map_err(|error| match error {
        precision_wire_model::TypedFailureBoundaryError::Operation(source) => source,
        precision_wire_model::TypedFailureBoundaryError::Unreported => {
            ContentProjectionError::UnreportedTypedFailure
        }
    })?;
    if outcome == Projection::Stopped {
        return Ok(ControlFlow::Break(()));
    }
    Ok(ControlFlow::Continue(selected))
}

fn classify_model_visit<Model: SourceModel>(
    source: &ModelVisitError<Model::Error, ContentProjectionError>,
) -> precision_wire_model::SourceFailureClass {
    match source {
        ModelVisitError::Model(source) => source.classify(Model::classify_source_failure),
        ModelVisitError::Visitor { source } => source.classify(),
    }
}

fn visit_model_projection<Model: SourceModel>(
    source: &mut ModelProjectionError<Model::Error>,
    visitor: &mut precision_wire_model::SourceDiagnosticVisitor<'_>,
) -> Result<ControlFlow<()>, precision_wire_model::SourceDiagnosticFinalizationError> {
    source.visit_diagnostics(Model::visit_source_failure_diagnostics, visitor)
}

fn visit_model_visit<Model: SourceModel>(
    source: &mut ModelVisitError<Model::Error, ContentProjectionError>,
    visitor: &mut precision_wire_model::SourceDiagnosticVisitor<'_>,
) -> Result<ControlFlow<()>, precision_wire_model::SourceDiagnosticFinalizationError> {
    source.visit_diagnostics(
        Model::visit_source_failure_diagnostics,
        ContentProjectionError::visit_diagnostics,
        visitor,
    )
}

fn visit_models_failure<Model: SourceModel>(
    source: &mut CollectionSourceError<ModelVisitError<Model::Error, ContentProjectionError>>,
    visitor: &mut precision_wire_model::SourceDiagnosticVisitor<'_>,
) -> Result<ControlFlow<()>, precision_wire_model::SourceDiagnosticFinalizationError> {
    source.visit_diagnostics(visit_model_visit::<Model>, visitor)
}

#[cfg(test)]
mod tests {
    use std::{cell::Cell, convert::Infallible, io};

    use precision_wire_model::{
        ReleaseToken, ScratchAccount, ScratchRefusal, SourceScratchReceipt, TypedFailureCapture,
    };

    use super::*;

    #[derive(Debug)]
    struct StopOnResultRelease<'scope> {
        capture: &'scope TypedFailureCapture,
        released: Cell<bool>,
        produced: Cell<bool>,
    }

    impl ScratchAccount for StopOnResultRelease<'_> {
        fn reserve(&self, _: u64, _: u64) -> Result<SourceScratchReceipt, ScratchRefusal> {
            Ok(SourceScratchReceipt::raw())
        }

        fn release(&self, _: ReleaseToken, _: u64, _: u64) {
            self.released.set(true);
            if self.produced.get() {
                assert_eq!(self.capture.capture(), Ok(true));
            }
        }

        fn admit_entries(&self, _: u64) -> Result<(), ScratchRefusal> {
            Ok(())
        }
    }

    #[test]
    fn prepared_content_releases_setup_then_honors_result_release_stop() {
        let outcome = precision_wire_model::with_typed_failure_scope(|capture| {
            let account = StopOnResultRelease {
                capture,
                released: Cell::new(false),
                produced: Cell::new(false),
            };
            let context = SourceContext::charged(&account);
            let value = with_prepared_content_failure::<Infallible, _>(
                &context,
                "value",
                |source| match *source {},
                |source, _| match *source {},
                || {
                    assert!(account.released.get());
                    account.produced.set(true);
                    Ok(ControlFlow::Continue(42))
                },
            )
            .unwrap();
            assert!(value.is_break());
            Err::<(), _>(io::Error::from(io::ErrorKind::Interrupted))
        });
        assert!(matches!(outcome,
            Err(precision_wire_model::TypedFailureBoundaryError::Operation(source))
                if source.kind() == io::ErrorKind::Interrupted
        ));
    }
}
