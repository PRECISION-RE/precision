//! Prepared wire-model projections used by integration fixtures.

use std::{error::Error, ops::ControlFlow};

use precision_wire_model::{
    self as wire, BufferedSource, BufferedSourceModel, ModelProjectionError, ModelVisitError,
    ModelVisitor, Projection, ProjectionError, SourceContext, SourceModel, SourceNode,
    StagedSource, WireValue,
};

fn prepare_with_factory<Prepared, Failure>(
    context: &SourceContext<'_>,
    bytes: u64,
    projection_failure: impl Fn(ProjectionError) -> Failure,
    prepare: impl FnOnce() -> Result<ControlFlow<(), Prepared>, Failure>,
) -> Result<ControlFlow<(), Prepared>, Failure> {
    if wire::projection_checkpoint()
        .map_err(&projection_failure)?
        .is_break()
    {
        return Ok(ControlFlow::Break(()));
    }
    let factory = context.reserve(1, bytes);
    if wire::projection_checkpoint()
        .map_err(&projection_failure)?
        .is_break()
    {
        return Ok(ControlFlow::Break(()));
    }
    let _factory = factory.map_err(|source| projection_failure(source.into()))?;
    prepare()
}

/// Prepares and projects a direct fixture through the supplied source account.
///
/// # Errors
/// The original preparation or direct projection refusal.
pub fn project_model_source<T: SourceModel>(
    context: &SourceContext<'_>,
    source: SourceNode<'_>,
    visitor: &mut ModelVisitor<'_>,
) -> Result<Projection, ModelProjectionError<T::Error>> {
    let ControlFlow::Continue(bytes) = wire::model_source_factory_bytes::<T>()? else {
        return Ok(Projection::Stopped);
    };
    let prepared = prepare_with_factory(context, bytes, ModelProjectionError::from, || {
        wire::prepare_model_source::<T>(context)
    })?;
    match prepared {
        ControlFlow::Continue(bootstrap) => wire::project_model_source(bootstrap, source, visitor),
        ControlFlow::Break(()) => Ok(Projection::Stopped),
    }
}

/// Prepares and projects a fixture through its acquired source model.
///
/// # Errors
/// The original preparation or acquired projection refusal.
pub fn project_model_acquired_source<T: SourceModel>(
    context: &SourceContext<'_>,
    source: BufferedSource<'_>,
    visitor: &mut ModelVisitor<'_>,
) -> Result<Projection, ModelProjectionError<T::Error>> {
    let bytes = wire::model_acquired_factory_bytes::<T>()?;
    let prepared = prepare_with_factory(context, bytes, ModelProjectionError::from, || {
        wire::prepare_acquired_model::<T>(context)
    })?;
    match prepared {
        ControlFlow::Continue(bootstrap) => {
            wire::project_model_acquired_source(bootstrap, source, visitor)
        }
        ControlFlow::Break(()) => Ok(Projection::Stopped),
    }
}

/// Prepares and projects a fixture through its staged source model.
///
/// # Errors
/// The original preparation or staged projection refusal.
pub fn project_model_staged_source<T: SourceModel>(
    context: &SourceContext<'_>,
    source: StagedSource<'_>,
    visitor: &mut ModelVisitor<'_>,
) -> Result<Projection, ModelProjectionError<T::Error>> {
    let bytes = wire::model_staged_factory_bytes::<T>()?;
    let prepared = prepare_with_factory(context, bytes, ModelProjectionError::from, || {
        wire::prepare_staged_model::<T>(context)
    })?;
    match prepared {
        ControlFlow::Continue(bootstrap) => {
            wire::project_model_staged_source(bootstrap, source, visitor)
        }
        ControlFlow::Break(()) => Ok(Projection::Stopped),
    }
}

/// Prepares and projects a fixture through its buffered source model.
///
/// # Errors
/// The original preparation or buffered projection refusal.
pub fn project_buffered_model_source<T: BufferedSourceModel>(
    context: &SourceContext<'_>,
    source: BufferedSource<'_>,
    visitor: &mut ModelVisitor<'_>,
) -> Result<Projection, ModelProjectionError<T::Error>> {
    let bytes = wire::buffered_model_factory_bytes::<T>()?;
    let prepared = prepare_with_factory(context, bytes, ModelProjectionError::from, || {
        wire::prepare_buffered_model::<T>(context)
    })?;
    match prepared {
        ControlFlow::Continue(bootstrap) => {
            wire::project_buffered_model_source(bootstrap, source, visitor)
        }
        ControlFlow::Break(()) => Ok(Projection::Stopped),
    }
}

/// A consumer of the projected values, which can stop the visit or refuse a value.
type FallibleVisitor<'consumer, Refusal> =
    dyn FnMut(&dyn WireValue) -> Result<ControlFlow<()>, Refusal> + 'consumer;

/// Prepares and visits a direct fixture with a fallible consumer.
///
/// # Errors
/// The original preparation, direct projection or consumer refusal.
pub fn try_project_model_source<T: SourceModel, Visitor: Error + 'static>(
    context: &SourceContext<'_>,
    source: SourceNode<'_>,
    visitor: &mut FallibleVisitor<'_, Visitor>,
) -> Result<Projection, ModelVisitError<T::Error, Visitor>> {
    let bytes = wire::direct_model_visit_factory_bytes::<T, Visitor>()
        .map_err(ModelProjectionError::from)?;
    let prepared = prepare_with_factory(
        context,
        bytes,
        |source| ModelProjectionError::from(source).into(),
        || wire::prepare_direct_model_visit::<T, Visitor>(context),
    )?;
    match prepared {
        ControlFlow::Continue(bootstrap) => {
            wire::try_project_model_source(bootstrap, source, visitor)
        }
        ControlFlow::Break(()) => Ok(Projection::Stopped),
    }
}

/// Prepares and visits an acquired fixture with a fallible consumer.
///
/// # Errors
/// The original preparation, acquired projection or consumer refusal.
pub fn try_project_model_acquired_source<T: SourceModel, Visitor: Error + 'static>(
    context: &SourceContext<'_>,
    source: BufferedSource<'_>,
    visitor: &mut FallibleVisitor<'_, Visitor>,
) -> Result<Projection, ModelVisitError<T::Error, Visitor>> {
    let bytes = wire::acquired_model_visit_factory_bytes::<T, Visitor>()
        .map_err(ModelProjectionError::from)?;
    let prepared = prepare_with_factory(
        context,
        bytes,
        |source| ModelProjectionError::from(source).into(),
        || wire::prepare_acquired_model_visit::<T, Visitor>(context),
    )?;
    match prepared {
        ControlFlow::Continue(bootstrap) => {
            wire::try_project_model_acquired_source(bootstrap, source, visitor)
        }
        ControlFlow::Break(()) => Ok(Projection::Stopped),
    }
}
