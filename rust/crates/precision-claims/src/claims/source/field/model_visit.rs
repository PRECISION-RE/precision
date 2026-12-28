use std::ops::ControlFlow;

use precision_wire_model::{
    ModelProjectionError, ModelVisitError, Projection, ProjectionError, ScratchGrant,
    ScratchRefusal, SourceContext, SourceModel, SourceOccurrence, TypedFailureBoundaryError,
    TypedFailureCapture, WireValue,
};

use super::ContentProjectionError;

type State<'call, 'account, 'source, 'visitor, Model> = (
    &'call SourceContext<'account>,
    &'call SourceOccurrence<'source>,
    &'call mut (
                   dyn FnMut(&dyn WireValue) -> Result<ControlFlow<()>, ContentProjectionError>
                       + 'visitor
               ),
    ScratchGrant<'account>,
    std::marker::PhantomData<fn() -> Model>,
);

/// Consumer of the projected value of one field.
type FieldVisitor<'call> =
    dyn FnMut(&dyn WireValue) -> Result<ControlFlow<()>, ContentProjectionError> + 'call;

pub(super) fn visit<Model: SourceModel>(
    context: &SourceContext<'_>,
    occurrence: &SourceOccurrence<'_>,
    visitor: &mut FieldVisitor<'_>,
) -> Result<Projection, ModelVisitError<Model::Error, ContentProjectionError>> {
    if precision_wire_model::model_projection_checkpoint::<Model::Error>()?.is_break() {
        return Ok(Projection::Stopped);
    }
    match context
        .local_source_checkpoint()
        .map_err(ModelProjectionError::<Model::Error>::from)?
    {
        Some(ControlFlow::Continue(())) => {
            return precision_wire_model::try_project_local_model_value::<Model, _, _>(
                context, occurrence, visitor,
            );
        }
        Some(ControlFlow::Break(())) => return Ok(Projection::Stopped),
        None => {}
    }
    // TODO: Separate occurrence setup-attempt custody from the retained result frame.
    // TODO: Complete returned-error transfer and caller destruction ownership.
    let bytes =
        const {
            precision_wire_model::checked_workspace_size(
                0,
                &[
                    size_of::<State<'_, '_, '_, '_, Model>>(),
                    size_of::<State<'_, '_, '_, '_, Model>>(),
                    size_of::<
                        fn(
                            &TypedFailureCapture,
                            State<'_, '_, '_, '_, Model>,
                        ) -> Result<
                            Projection,
                            ModelVisitError<Model::Error, ContentProjectionError>,
                        >,
                    >(),
                    size_of::<TypedFailureCapture>(),
                    size_of::<
                        Result<Projection, ModelVisitError<Model::Error, ContentProjectionError>>,
                    >(),
                    size_of::<
                        Result<Projection, ModelVisitError<Model::Error, ContentProjectionError>>,
                    >(),
                    size_of::<
                        Result<
                            Projection,
                            TypedFailureBoundaryError<
                                ModelVisitError<Model::Error, ContentProjectionError>,
                            >,
                        >,
                    >(),
                    size_of::<Result<ScratchGrant<'_>, ScratchRefusal>>(),
                    size_of::<ScratchGrant<'_>>(),
                ],
            )
        }
        .map_err(ModelProjectionError::<Model::Error>::from)?;
    let frame = context.reserve(1, bytes);
    if precision_wire_model::model_projection_checkpoint::<Model::Error>()?.is_break() {
        return Ok(Projection::Stopped);
    }
    let frame = frame.map_err(ModelProjectionError::<Model::Error>::Scratch)?;
    precision_wire_model::with_typed_failure_state(
        (
            context,
            occurrence,
            visitor,
            frame,
            std::marker::PhantomData,
        ),
        run::<Model>,
    )
    .map_err(|error| match error {
        TypedFailureBoundaryError::Operation(source) => source,
        TypedFailureBoundaryError::Unreported => {
            ModelVisitError::Model(ModelProjectionError::Protocol {
                source: ProjectionError::UnreportedTypedFailure,
            })
        }
    })
}

fn run<Model: SourceModel>(
    capture: &TypedFailureCapture,
    (context, occurrence, visitor, frame, _): State<'_, '_, '_, '_, Model>,
) -> Result<Projection, ModelVisitError<Model::Error, ContentProjectionError>> {
    let outcome = run_prepared::<Model>(capture, context, occurrence, visitor);
    drop(frame);
    if outcome.is_ok()
        && precision_wire_model::model_projection_checkpoint::<Model::Error>()?.is_break()
    {
        return Ok(Projection::Stopped);
    }
    outcome
}

fn run_prepared<Model: SourceModel>(
    capture: &TypedFailureCapture,
    context: &SourceContext<'_>,
    occurrence: &SourceOccurrence<'_>,
    visitor: &mut FieldVisitor<'_>,
) -> Result<Projection, ModelVisitError<Model::Error, ContentProjectionError>> {
    let support_bytes = match const {
        precision_wire_model::checked_workspace_size(
            0,
            &[
                size_of::<Result<u64, ProjectionError>>(),
                size_of::<Result<ScratchGrant<'_>, ScratchRefusal>>(),
                size_of::<ScratchGrant<'_>>(),
                size_of::<ScratchGrant<'_>>(),
                size_of::<u64>(),
            ],
        )
    } {
        Ok(bytes) => bytes,
        Err(source) => return select::<Model>(capture, ModelVisitError::Model(source.into())),
    };
    let support = match context.reserve(1, support_bytes) {
        Ok(support) => support,
        Err(source) => {
            return select::<Model>(
                capture,
                ModelVisitError::Model(ModelProjectionError::Scratch(source)),
            );
        }
    };
    if precision_wire_model::model_projection_checkpoint::<Model::Error>()?.is_break() {
        return Ok(Projection::Stopped);
    }
    let bytes = match precision_wire_model::value_model_visit_factory_bytes::<
        Model,
        _,
        ContentProjectionError,
    >(occurrence)
    {
        Ok(bytes) => bytes,
        Err(source) => return select::<Model>(capture, ModelVisitError::Model(source.into())),
    };
    let factory = match context.reserve(1, bytes) {
        Ok(factory) => factory,
        Err(source) => {
            return select::<Model>(
                capture,
                ModelVisitError::Model(ModelProjectionError::Scratch(source)),
            );
        }
    };
    let bootstrap =
        match precision_wire_model::prepare_value_model_visit::<Model, _, ContentProjectionError>(
            context,
        ) {
            Ok(ControlFlow::Continue(bootstrap)) => bootstrap,
            Ok(ControlFlow::Break(())) => return Ok(Projection::Stopped),
            Err(source) => {
                let outcome = select::<Model>(capture, source);
                drop(factory);
                return outcome;
            }
        };
    drop(factory);
    if precision_wire_model::model_projection_checkpoint::<Model::Error>()?.is_break() {
        return Ok(Projection::Stopped);
    }
    drop(support);
    if precision_wire_model::model_projection_checkpoint::<Model::Error>()?.is_break() {
        return Ok(Projection::Stopped);
    }
    match precision_wire_model::try_project_model_value::<Model, _, ContentProjectionError>(
        bootstrap, occurrence, visitor,
    ) {
        Ok(projected) => Ok(projected),
        Err(source) => select::<Model>(capture, source),
    }
}

fn select<Model: SourceModel>(
    capture: &TypedFailureCapture,
    source: ModelVisitError<Model::Error, ContentProjectionError>,
) -> Result<Projection, ModelVisitError<Model::Error, ContentProjectionError>> {
    match precision_wire_model::model_projection_checkpoint::<Model::Error>() {
        Ok(ControlFlow::Continue(())) => {}
        Ok(ControlFlow::Break(())) => return Ok(Projection::Stopped),
        Err(source) => return Err(ModelVisitError::Model(source)),
    }
    match capture.capture() {
        Ok(true) => Err(source),
        Ok(false) => Ok(Projection::Stopped),
        Err(source) => Err(ModelVisitError::Model(source.into())),
    }
}
