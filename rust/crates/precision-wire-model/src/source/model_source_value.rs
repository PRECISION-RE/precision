use std::ops::ControlFlow;

use super::{
    ModelEntrance, ModelProjectionError, ModelVisitor, SourceModel, SourceValue,
    project_model_acquired_source, project_model_staged_source,
};
use crate::SourceContext;
use crate::{BufferedConsumption, Projection, SourceContract};

pub(super) mod entrance_callback;
mod entrance_frame;
use entrance_frame::EntranceFrame;

pub(super) fn replay_contract<T: SourceModel, S: SourceValue + ?Sized>(
    context: &SourceContext<'_>,
    source: &S,
) -> SourceContract {
    if T::SOURCE_CONTRACT == SourceContract::Direct
        && T::INHERITS_BUFFERED_OPERATION
        && source
            .inherited_normalization()
            .is_some_and(|normalization| normalization.consumption_in(context, source).is_some())
    {
        SourceContract::Buffered
    } else {
        T::SOURCE_CONTRACT
    }
}

/// Operation run on the entrance a route selects.
type EntranceOperation<State, E> =
    for<'node, 'scope> fn(
        &mut State,
        ModelEntrance<'node, 'scope>,
    ) -> Result<Projection, ModelProjectionError<E>>;

/// Routes one replayable source value through the entrance that its model declares.
///
/// The three contracts are routed here alone; projection and construction supply the operation.
///
/// # Errors
/// Original workspace, acquisition, operation or source/model protocol refusal.
pub(crate) fn route_model_entrance<T: SourceModel, S: SourceValue + ?Sized, State>(
    context: &SourceContext<'_>,
    source: &S,
    consumption: Option<BufferedConsumption>,
    operation: EntranceOperation<State, T::Error>,
    mut state: State,
) -> Result<Projection, ModelProjectionError<T::Error>> {
    if crate::traversal::projection_checkpoint_located()?.is_break() {
        return Ok(Projection::Stopped);
    }
    let _scope = crate::traversal::root_scope::RootScope::enter();
    let std::ops::ControlFlow::Continue(frame) = EntranceFrame::<T::Error>::new(context)? else {
        return Ok(Projection::Stopped);
    };
    let projected = match replay_contract::<T, S>(context, source) {
        SourceContract::Direct => {
            entrance_callback::project_direct(context, source, operation, &mut state, &frame)
        }
        SourceContract::Staged => {
            entrance_callback::project_staged(context, source, operation, &mut state, &frame)
        }
        SourceContract::Buffered => entrance_callback::project_acquired(
            context,
            source,
            consumption,
            operation,
            &mut state,
            &frame,
        ),
    };
    let projected = match projected {
        Ok(outcome) => Ok(outcome),
        Err(source) => Ok(frame.refuse(source).into()),
    };
    frame.finish(projected)
}

/// Validates one replayable model through its explicit acquisition and checked conversion contract.
/// The caller owns the consumer environment and returned result through transfer.
///
/// # Errors
/// Original workspace, acquisition, model or source/model protocol refusal.
pub fn project_model_value<T: SourceModel, S: SourceValue + ?Sized>(
    context: &SourceContext<'_>,
    source: &S,
    consumer: &mut ModelVisitor<'_>,
) -> Result<Projection, ModelProjectionError<T::Error>> {
    project_model_value_with_setup::<T, S>(context, source, consumer, None)
}

pub(super) fn project_model_value_with_setup<'account, T: SourceModel, S: SourceValue + ?Sized>(
    context: &SourceContext<'account>,
    source: &S,
    consumer: &mut ModelVisitor<'_>,
    setup: Option<crate::ScratchGrant<'account>>,
) -> Result<Projection, ModelProjectionError<T::Error>> {
    match super::model_visit::try_project_local_model_value_with_setup::<
        T,
        S,
        std::convert::Infallible,
    >(context, source, &mut |value| Ok(consumer(value)), setup)
    {
        Ok(projected) => Ok(projected),
        Err(super::ModelVisitError::Model(source)) => Err(source),
        Err(super::ModelVisitError::Visitor { source }) => match source {},
    }
}

struct ProjectState<'call, 'visitor, 'account> {
    context: &'call SourceContext<'account>,
    consumer: &'call mut ModelVisitor<'visitor>,
    capture: &'call crate::TypedFailureCapture,
    setup: Option<crate::ScratchGrant<'account>>,
}

pub(super) fn project_model_entrance<'account, T: SourceModel>(
    context: &SourceContext<'account>,
    capture: &crate::TypedFailureCapture,
    entrance: ModelEntrance<'_, '_>,
    consumer: &mut ModelVisitor<'_>,
    setup: Option<crate::ScratchGrant<'account>>,
) -> Result<Projection, ModelProjectionError<T::Error>> {
    if crate::model_projection_checkpoint::<T::Error>()?.is_break() {
        return Ok(Projection::Stopped);
    }
    let mut state = ProjectState {
        context,
        consumer,
        capture,
        setup,
    };
    project_entry::<T>(&mut state, entrance)
}

pub(super) fn project_buffered_entrance<'account, T: crate::BufferedSourceModel>(
    context: &SourceContext<'account>,
    capture: &crate::TypedFailureCapture,
    source: crate::BufferedSource<'_>,
    consumer: &mut ModelVisitor<'_>,
    setup: Option<crate::ScratchGrant<'account>>,
) -> Result<Projection, ModelProjectionError<T::Error>> {
    if crate::model_projection_checkpoint::<T::Error>()?.is_break() {
        return Ok(Projection::Stopped);
    }
    match context
        .local_source_checkpoint()
        .map_err(crate::traversal::root_scope::record_located)?
    {
        Some(ControlFlow::Continue(())) => {
            return super::model_visit::project_local_buffered_model_source::<T>(
                context, source, consumer, setup,
            );
        }
        Some(ControlFlow::Break(())) => return Ok(Projection::Stopped),
        None => {}
    }
    let bytes = super::buffered_model_factory_bytes::<T>()
        .map_err(crate::traversal::root_scope::record_located)?;
    let source_bytes =
        const { crate::checked_workspace_size(0, &[size_of::<crate::BufferedSource<'_>>()]) }
            .map_err(crate::traversal::root_scope::record_located)?;
    let bytes = bytes
        .checked_add(source_bytes)
        .ok_or(crate::ProjectionError::WorkspaceSizeOverflow)
        .map_err(crate::traversal::root_scope::record_located)?;
    let grant = context
        .reserve(1, bytes)
        .map_err(|source| crate::traversal::root_scope::record_located(source.into()));
    if crate::model_projection_checkpoint::<T::Error>()?.is_break() {
        return Ok(Projection::Stopped);
    }
    let grant = grant?;
    drop(setup);
    if crate::model_projection_checkpoint::<T::Error>()?.is_break() {
        return Ok(Projection::Stopped);
    }
    let bootstrap = match super::prepare_buffered_model::<T>(context) {
        Ok(ControlFlow::Continue(bootstrap)) => bootstrap,
        Ok(ControlFlow::Break(())) => return Ok(Projection::Stopped),
        Err(source) => {
            let outcome = match capture.capture_located() {
                Ok(true) => Err(source),
                Ok(false) => Ok(Projection::Stopped),
                Err(located) => Err(located.into()),
            };
            drop(grant);
            return outcome;
        }
    };
    drop(grant);
    if crate::model_projection_checkpoint::<T::Error>()?.is_break() {
        return Ok(Projection::Stopped);
    }
    super::project_buffered_model_source::<T>(bootstrap, source, consumer)
}

#[expect(
    clippy::needless_pass_by_value,
    reason = "the callback that receives this value owns it"
)]
fn project_entry<T: SourceModel>(
    state: &mut ProjectState<'_, '_, '_>,
    entrance: ModelEntrance<'_, '_>,
) -> Result<Projection, ModelProjectionError<T::Error>> {
    macro_rules! prepared {
        ($bytes:expr, $prepare:expr, $project:ident, $source:expr, $source_type:ty) => {{
            let bytes = $bytes.map_err(crate::traversal::root_scope::record_located)?;
            let source_bytes =
                const { crate::checked_workspace_size(0, &[size_of::<$source_type>()]) }
                    .map_err(crate::traversal::root_scope::record_located)?;
            let bytes = bytes
                .checked_add(source_bytes)
                .ok_or(crate::ProjectionError::WorkspaceSizeOverflow)
                .map_err(crate::traversal::root_scope::record_located)?;
            let grant = state
                .context
                .reserve(1, bytes)
                .map_err(|source| crate::traversal::root_scope::record_located(source.into()));
            if crate::model_projection_checkpoint::<T::Error>()?.is_break() {
                return Ok(Projection::Stopped);
            }
            let grant = grant?;
            drop(state.setup.take());
            if crate::model_projection_checkpoint::<T::Error>()?.is_break() {
                return Ok(Projection::Stopped);
            }
            let bootstrap = match $prepare {
                Ok(ControlFlow::Continue(bootstrap)) => bootstrap,
                Ok(ControlFlow::Break(())) => return Ok(Projection::Stopped),
                Err(source) => {
                    let outcome = match state.capture.capture_located() {
                        Ok(true) => Err(source),
                        Ok(false) => Ok(Projection::Stopped),
                        Err(located) => Err(located.into()),
                    };
                    drop(grant);
                    return outcome;
                }
            };
            drop(grant);
            if crate::model_projection_checkpoint::<T::Error>()?.is_break() {
                return Ok(Projection::Stopped);
            }
            $project::<T>(bootstrap, $source, state.consumer)
        }};
    }
    match entrance {
        ModelEntrance::Direct(node) => {
            match super::model_visit::try_project_local_model_source_with_setup::<
                T,
                std::convert::Infallible,
            >(
                state.context,
                node,
                &mut |value| Ok((state.consumer)(value)),
                state.setup.take(),
            ) {
                Ok(projected) => Ok(projected),
                Err(super::ModelVisitError::Model(source)) => Err(source),
                Err(super::ModelVisitError::Visitor { source }) => match source {},
            }
        }
        ModelEntrance::Staged(prepared) => {
            prepared!(
                super::model_staged_factory_bytes::<T>(),
                super::prepare_staged_model::<T>(state.context),
                project_model_staged_source,
                prepared,
                crate::StagedSource<'_>
            )
        }
        ModelEntrance::Acquired(acquired) => {
            prepared!(
                super::model_acquired_factory_bytes::<T>(),
                super::prepare_acquired_model::<T>(state.context),
                project_model_acquired_source,
                acquired,
                crate::BufferedSource<'_>
            )
        }
    }
}
