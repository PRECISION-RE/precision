#![expect(
    clippy::similar_names,
    reason = "`content` names the claim content and `context` the source context"
)]

use std::{cell::RefCell, ops::ControlFlow};

use precision_wire_model::{
    Projection, ProjectionError, SourceContext, SourceNode, SourceObject,
    SourceProjectionBootstrap, SourceValue, SourceVisitor, TypedFailureCapture,
    checked_workspace_size, project_source_in, projection_checkpoint, try_project_local_source,
    with_typed_failure_scope,
};

use super::super::error::ContentProjectionError;
use super::with_identity_scratch;

/// Hashes an observed leaf without reopening a generic source value.
pub(super) fn replay_text_member(
    context: &SourceContext<'_>,
    content: &SourceObject<'_>,
    path: &[&str],
    mut consume: impl FnMut(SourceNode<'_>) -> Result<ControlFlow<()>, ContentProjectionError>,
) -> Result<ControlFlow<()>, ContentProjectionError> {
    if !content.has_observed_text_path(path) {
        return replay_member(context, content, path, consume);
    }
    let bytes = checked_workspace_size(
        0,
        &[
            size_of_val(&consume),
            size_of::<RefCell<Option<ContentProjectionError>>>(),
            size_of::<TypedFailureCapture>(),
            size_of::<Result<ControlFlow<()>, ContentProjectionError>>(),
            size_of::<
                Result<
                    ControlFlow<()>,
                    precision_wire_model::TypedFailureBoundaryError<ContentProjectionError>,
                >,
            >(),
            size_of::<(&SourceObject<'_>, &[&str], Option<ControlFlow<()>>)>(),
            size_of::<(
                &mut Option<ControlFlow<()>>,
                &RefCell<Option<ContentProjectionError>>,
                &TypedFailureCapture,
                SourceNode<'_>,
            )>(),
        ],
    )?;
    with_identity_scratch(context, bytes, || {
        with_typed_failure_scope(|capture| {
            let failure = RefCell::new(None);
            let mut delivered = None;
            let projected = content.visit_observed_text_path(path, &mut |node| {
                let outcome = match delivered {
                    None => consume(node),
                    Some(ControlFlow::Continue(())) => Err(ProjectionError::RepeatedRoot.into()),
                    Some(ControlFlow::Break(())) => Err(ProjectionError::ContinueAfterStop.into()),
                };
                let flow = match outcome {
                    Ok(flow) => flow,
                    Err(source) => {
                        capture.retain_failure(
                            &failure,
                            || source,
                            ContentProjectionError::Projection,
                        );
                        ControlFlow::Break(())
                    }
                };
                delivered = Some(flow);
                flow
            });
            if let Some(source) = failure.into_inner() {
                return Err(source);
            }
            if projection_checkpoint()?.is_break() || projected.is_break() {
                return Ok(ControlFlow::Break(()));
            }
            match delivered {
                Some(ControlFlow::Continue(())) => Ok(ControlFlow::Continue(())),
                Some(ControlFlow::Break(())) => Err(ProjectionError::ContinueAfterStop.into()),
                None => Err(ProjectionError::ZeroRoot.into()),
            }
        })
        .map_err(|error| match error {
            precision_wire_model::TypedFailureBoundaryError::Operation(source) => source,
            precision_wire_model::TypedFailureBoundaryError::Unreported => {
                ContentProjectionError::UnreportedTypedFailure
            }
        })
    })
}

/// Runs a validated member consumer under the original checked source and allocation account.
pub(super) fn replay_member<T>(
    context: &SourceContext<'_>,
    content: &SourceObject<'_>,
    path: &[&str],
    mut consume: impl FnMut(SourceNode<'_>) -> Result<ControlFlow<(), T>, ContentProjectionError>,
) -> Result<ControlFlow<(), T>, ContentProjectionError> {
    let bytes = checked_workspace_size(
        0,
        &[
            size_of_val(&consume),
            size_of::<Option<T>>(),
            size_of::<RefCell<Option<ContentProjectionError>>>(),
            size_of::<TypedFailureCapture>(),
            size_of::<Result<ControlFlow<(), T>, ContentProjectionError>>(),
            size_of::<
                Result<
                    ControlFlow<(), T>,
                    precision_wire_model::TypedFailureBoundaryError<ContentProjectionError>,
                >,
            >(),
            size_of::<Result<Projection, ProjectionError>>(),
            size_of::<(&SourceContext<'_>, &SourceObject<'_>, &[&str])>(),
            SourceObject::verified_member_path_workspace_bytes(),
            size_of::<(
                &mut Option<T>,
                &RefCell<Option<ContentProjectionError>>,
                &TypedFailureCapture,
            )>(),
        ],
    )?;
    with_identity_scratch(context, bytes, || {
        with_typed_failure_scope(|capture| {
            let path = content
                .verified_member_path(path)
                .ok_or(ProjectionError::UnreportedTypedFailure)?;
            let failure = RefCell::new(None);
            let mut value = None;
            let projected = project_path(context, &path, &mut |node| match consume(node) {
                Ok(ControlFlow::Continue(result)) => {
                    value = Some(result);
                    ControlFlow::Continue(())
                }
                Ok(ControlFlow::Break(())) => ControlFlow::Break(()),
                Err(source) => {
                    capture.retain_failure(&failure, || source, ContentProjectionError::Projection);
                    ControlFlow::Break(())
                }
            });
            if let Err(source) = projected {
                capture.retain_failure(
                    &failure,
                    || source.into(),
                    ContentProjectionError::Projection,
                );
            }
            let outcome = match failure.into_inner() {
                Some(source) => Err(source),
                None => match projected {
                    Ok(Projection::Completed) => value
                        .map(ControlFlow::Continue)
                        .ok_or(ProjectionError::UnreportedTypedFailure.into()),
                    Ok(Projection::Stopped) | Err(_) => Ok(ControlFlow::Break(())),
                },
            }?;
            if projection_checkpoint()?.is_break() {
                return Ok(ControlFlow::Break(()));
            }
            Ok(outcome)
        })
        .map_err(|error| match error {
            precision_wire_model::TypedFailureBoundaryError::Operation(source) => source,
            precision_wire_model::TypedFailureBoundaryError::Unreported => {
                ContentProjectionError::UnreportedTypedFailure
            }
        })
    })
}

fn project_path<S: SourceValue>(
    context: &SourceContext<'_>,
    source: &S,
    consumer: &mut SourceVisitor<'_>,
) -> Result<Projection, ProjectionError> {
    if let Some(projected) = try_project_local_source(context, source, consumer)? {
        return Ok(projected);
    }
    let bytes = SourceProjectionBootstrap::<S>::factory_bytes()?;
    let factory = context.reserve(1, bytes);
    if projection_checkpoint()?.is_break() {
        return Ok(Projection::Stopped);
    }
    let factory = factory?;
    let ControlFlow::Continue(bootstrap) = SourceProjectionBootstrap::new(context)? else {
        return Ok(Projection::Stopped);
    };
    drop(factory);
    if projection_checkpoint()?.is_break() {
        return Ok(Projection::Stopped);
    }
    project_source_in(bootstrap, source, consumer)
}
