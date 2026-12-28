use crate::source::value_consumer::ValueConsumer;
use std::{convert::Infallible, error::Error, ops::ControlFlow};

use super::local::{
    BufferedTextAction, BufferedTextProjection, ModelErrorReporter, Selection,
    check_local_acquired_model, visit_buffered_text, visit_with_reported_action,
    visit_with_selected_action,
};
use crate::source::buffered::{
    acquire_source_in_reported_frame, acquire_source_locally, local_acquisition_delivery_bytes,
    local_acquisition_reported_bytes,
};
use crate::source::projection::{local_source_root_bytes, project_source_located};
use crate::traversal::root_protocol::{
    RootDelivery, local_root_workspace_bytes, try_root_protocol_located,
};
use crate::traversal::root_scope::{Located, RootScope, record_located};
use crate::{
    BufferedSource, BufferedSourceError, ModelProjectionError, ModelVisitError, Projection,
    SourceContext, SourceContract, SourceModel, SourceValue, TypedFailureCapture, WireValue,
    select_failure,
};

/// Visits an acquired model through the source's original complete acquisition.
///
/// The caller owns the producer, consumer and result storage.
///
/// # Errors
/// Original admission, acquisition, model, consumer or root protocol refusal.
pub fn try_project_local_acquired_model_value<T, S, V>(
    context: &SourceContext<'_>,
    source: &S,
    consumer: ValueConsumer<'_, V>,
) -> Result<Projection, ModelVisitError<T::Error, V>>
where
    T: SourceModel,
    S: SourceValue + ?Sized,
    V: Error + 'static,
{
    if check_local_acquired_model::<T>()?.is_break() {
        return Ok(Projection::Stopped);
    }
    try_project_local_model_value::<T, S, V>(context, source, consumer)
}

/// Visits a replayable value and reports the original consumer failure.
///
/// The caller owns the source, consumer environment and receiving result. Acquisition follows
/// the declared model contract and uses the original account's scoped visitation.
///
/// # Errors
/// Original admission, acquisition, model, consumer or root protocol refusal.
pub fn try_project_local_model_value<T, S, V>(
    context: &SourceContext<'_>,
    source: &S,
    consumer: ValueConsumer<'_, V>,
) -> Result<Projection, ModelVisitError<T::Error, V>>
where
    T: SourceModel,
    S: SourceValue + ?Sized,
    V: Error + 'static,
{
    try_project_local_model_value_with_setup::<T, S, V>(context, source, consumer, None)
}

/// Visits a model with a declared scalar projection for original text.
/// The ordinary model receives all other original source shapes.
/// The caller supplies the equivalent text projection and its workspace size.
///
/// # Errors
/// Original admission, acquisition, model, consumer or root protocol refusal.
#[doc(hidden)]
pub fn try_project_local_model_value_with_buffered_text<T, S, V>(
    context: &SourceContext<'_>,
    source: &S,
    consumer: ValueConsumer<'_, V>,
    project: BufferedTextProjection<T::Error>,
    workspace: fn() -> Result<u64, crate::ProjectionError>,
    consume: &mut impl FnMut(u64) -> Result<ControlFlow<()>, V>,
) -> Result<Projection, ModelVisitError<T::Error, V>>
where
    T: SourceModel,
    S: SourceValue + ?Sized,
    V: Error + 'static,
{
    let checkpoint = if T::SOURCE_CONTRACT == SourceContract::Direct {
        crate::check_direct_model::<T>()?
    } else {
        crate::model_projection_checkpoint::<T::Error>()?
    };
    if checkpoint.is_break() {
        return Ok(Projection::Stopped);
    }
    let mut text = BufferedTextAction {
        project,
        workspace,
        consumer_bytes: size_of_val(consume),
        consume,
    };
    project_local_model_value::<T, S, V, _>(context, source, consumer, (), Some(&mut text))
}

#[derive(Clone, Copy)]
enum LocalReplay {
    Direct,
    Buffered,
    ReportedBuffered,
    Staged,
}

pub(in crate::source) fn try_project_local_model_value_with_setup<'account, T, S, V>(
    context: &SourceContext<'account>,
    source: &S,
    consumer: ValueConsumer<'_, V>,
    setup: Option<crate::ScratchGrant<'account>>,
) -> Result<Projection, ModelVisitError<T::Error, V>>
where
    T: SourceModel,
    S: SourceValue + ?Sized,
    V: Error + 'static,
{
    if crate::model_projection_checkpoint::<T::Error>()?.is_break() {
        return Ok(Projection::Stopped);
    }
    match setup {
        Some(setup) => {
            project_local_model_value::<T, S, V, _>(context, source, consumer, setup, None)
        }
        None => project_local_model_value::<T, S, V, _>(context, source, consumer, (), None),
    }
}

#[expect(
    clippy::too_many_lines,
    reason = "one admission and the releases of its guards stay in one body, where their order reads"
)]
fn project_local_model_value<T, S, V, Setup>(
    context: &SourceContext<'_>,
    source: &S,
    consumer: ValueConsumer<'_, V>,
    setup: Setup,
    mut text: Option<&mut BufferedTextAction<'_, T::Error, V>>,
) -> Result<Projection, ModelVisitError<T::Error, V>>
where
    T: SourceModel,
    S: SourceValue + ?Sized,
    V: Error + 'static,
{
    let _scope = RootScope::enter();
    let contract = crate::source::model_source_value::replay_contract::<T, S>(context, source);
    // A declared scalar projector belongs to its own source entrance.
    if contract != T::SOURCE_CONTRACT {
        text = None;
    }
    let replay = match contract {
        SourceContract::Direct => LocalReplay::Direct,
        SourceContract::Buffered if text.is_some() && context.can_share_local_acquisition() => {
            LocalReplay::ReportedBuffered
        }
        SourceContract::Buffered => LocalReplay::Buffered,
        SourceContract::Staged => LocalReplay::Staged,
    };
    let source_protocol = match replay {
        LocalReplay::Direct => local_source_root_bytes(),
        LocalReplay::ReportedBuffered => {
            local_acquisition_reported_bytes::<S>().and_then(|bytes| {
                crate::checked_workspace_size(
                    bytes,
                    &[
                        size_of::<
                            &mut dyn for<'scope> FnMut(BufferedSource<'scope>) -> ControlFlow<()>,
                        >(),
                        size_of::<&mut dyn FnMut(BufferedSourceError) -> ControlFlow<()>>(),
                        size_of::<(&TypedFailureCapture, &Selection<T::Error, V>)>(),
                    ],
                )
            })
        }
        LocalReplay::Buffered => crate::checked_workspace_size(
            0,
            &[
                size_of::<&mut dyn for<'scope> FnMut(BufferedSource<'scope>) -> ControlFlow<()>>(),
                size_of::<BufferedSource<'_>>(),
                size_of::<Result<Projection, BufferedSourceError>>(),
            ],
        ),
        LocalReplay::Staged => crate::source::staged::caller_support_bytes().and_then(|bytes| {
            crate::checked_workspace_size(
                bytes,
                &[
                    size_of::<
                        &mut dyn for<'scope> FnMut(crate::StagedSource<'scope>) -> ControlFlow<()>,
                    >(),
                    size_of::<crate::StagedSource<'_>>(),
                    size_of::<Result<Projection, crate::ProjectionError>>(),
                ],
            )
        }),
    }
    .map_err(record_located)
    .map_err(ModelProjectionError::from)?;
    let preparation = crate::checked_workspace_size(0, &[size_of::<Setup>()])
        .map_err(record_located)
        .map_err(ModelProjectionError::from)?;
    // While producing the model, the selected cause may coexist with a raw
    // acquisition failure. The typed reply receives that cause after replay.
    let running =
        crate::checked_workspace_size(source_protocol, &[size_of::<Selection<T::Error, V>>()]);
    // The admitted operation yields its selected error once. The scratch
    // wrapper moves that reply out of its temporary slot before returning it.
    let transfer =
        size_of::<Option<Result<Projection, ModelVisitError<T::Error, V>>>>().max(size_of::<
            Result<ControlFlow<(), Projection>, ModelVisitError<T::Error, V>>,
        >()) as u64;
    let running = running
        .map_err(record_located)
        .map_err(ModelProjectionError::from)?
        .max(transfer);
    let direct_reply = if matches!(replay, LocalReplay::Direct) {
        let delivery = crate::traversal::root_protocol::local_node_delivering_bytes::<
            crate::SourceVisitor<'_>,
        >(0)
        .and_then(|delivering| {
            crate::checked_workspace_size(delivering, &[size_of::<Selection<T::Error, V>>()])
        })
        .map_err(record_located)
        .map_err(ModelProjectionError::from)?;
        usize::try_from(running.saturating_sub(delivery))
            .map_err(|_| record_located(crate::ProjectionError::WorkspaceSizeOverflow))
            .map_err(ModelProjectionError::from)?
    } else {
        0
    };
    let resident = crate::checked_workspace_size(
        0,
        &[
            context.local_scratch_guard_bytes(),
            size_of::<RootScope>(),
            size_of::<Option<TypedFailureCapture>>(),
            size_of::<&SourceContext<'_>>(),
            size_of::<&S>(),
            size_of::<&mut dyn FnMut(&dyn WireValue) -> Result<ControlFlow<()>, V>>(),
            size_of::<ControlFlow<()>>(),
            size_of::<LocalReplay>(),
            size_of::<usize>(),
            text.as_deref().map_or(0, |action| {
                size_of_val(action) + size_of::<&mut BufferedTextAction<'_, T::Error, V>>()
            }),
            text.as_deref().map_or(0, |action| action.consumer_bytes),
        ],
    )
    .map_err(record_located)
    .map_err(ModelProjectionError::from)?;
    let mut capture = None;
    let mut run = || {
        let capture = capture.insert(TypedFailureCapture::new());
        if crate::model_projection_checkpoint::<T::Error>()?.is_break() {
            return Ok(Projection::Stopped);
        }
        let selected = Selection::<T::Error, V>::default();
        match replay {
            LocalReplay::Direct => {
                let projected = project_source_located(source, &mut |node| {
                    if let Some(action) = text.as_deref_mut()
                        && let crate::SourceNode::Text(label) = node
                    {
                        // The located verdict does not exist until the source
                        // and its checked node delivery have both returned.
                        return visit_buffered_text(
                            context,
                            label,
                            action,
                            capture,
                            &selected,
                            direct_reply,
                        );
                    }
                    let projected = visit_with_selected_action(
                        context,
                        node,
                        crate::source::model_projection::direct::<T>,
                        consumer,
                        capture,
                        &selected,
                    );
                    select_model_result(capture, &selected, projected)
                });
                finish_local_replay(selected, projected, ModelProjectionError::from)
            }
            LocalReplay::Buffered | LocalReplay::ReportedBuffered => {
                let has_text_projection = text.is_some();
                let mut receive = |source: BufferedSource<'_>| {
                    if let Some(action) = text.as_deref_mut()
                        && let crate::SourceNode::Text(label) = source.node()
                    {
                        // The reported producer's refusal is selected after this scalar
                        // delivery has returned. The consumed input lends that slot.
                        let admitted_delivery = if matches!(replay, LocalReplay::ReportedBuffered) {
                            local_acquisition_delivery_bytes()
                        } else {
                            0
                        };
                        return visit_buffered_text(
                            context,
                            label,
                            action,
                            capture,
                            &selected,
                            admitted_delivery,
                        );
                    }
                    let projected = visit_with_selected_action(
                        context,
                        source,
                        T::with_acquired_source,
                        consumer,
                        capture,
                        &selected,
                    );
                    select_model_result(capture, &selected, projected)
                };
                if matches!(replay, LocalReplay::ReportedBuffered) {
                    let mut report = |source: BufferedSourceError| {
                        if selected.borrow().is_none() {
                            let failure = match capture.capture() {
                                Ok(true) => Some(source),
                                Ok(false) => None,
                                Err(prior) => Some(prior.into()),
                            };
                            if let Some(source) = failure {
                                *selected.borrow_mut() = Some(crate::SelectedFailure::Failure(
                                    ModelVisitError::Model(source.into()),
                                ));
                            }
                        }
                        ControlFlow::Break(())
                    };
                    let projected = acquire_source_in_reported_frame(
                        context,
                        source,
                        &mut receive,
                        &mut report,
                    );
                    finish_local_replay(selected, Ok::<_, Infallible>(projected), |never| {
                        match never {}
                    })
                } else {
                    let projected = if has_text_projection {
                        acquire_source_locally::<S, true>(context, source, None, &mut receive)
                    } else {
                        acquire_source_locally::<S, false>(context, source, None, &mut receive)
                    };
                    finish_local_replay(selected, projected, ModelProjectionError::from)
                }
            }
            LocalReplay::Staged => {
                let projected =
                    crate::source::staged::stage_source_in(context, source, &mut |source| {
                        let projected = visit_with_selected_action(
                            context,
                            source,
                            T::with_staged_source,
                            consumer,
                            capture,
                            &selected,
                        );
                        select_model_result(capture, &selected, projected)
                    });
                finish_local_replay(selected, projected, ModelProjectionError::from)
            }
        }
    };
    let map_projection =
        |source| ModelVisitError::<T::Error, V>::Model(ModelProjectionError::from(source));
    let projected = if preparation == 0 {
        // The admission reply is consumed before the original producer runs.
        context.with_local_scratch_phases(
            resident,
            running,
            || {
                drop(setup);
                run()
            },
            map_projection,
        )?
    } else {
        let bytes = resident
            .checked_add(running)
            .ok_or(crate::ProjectionError::WorkspaceSizeOverflow)
            .map_err(record_located)
            .map_err(ModelProjectionError::from)?;
        context.with_prepared_local_scratch(
            bytes,
            preparation,
            |prepared| {
                drop(setup);
                prepared.complete();
                run()
            },
            map_projection,
        )?
    };
    Ok(match projected {
        ControlFlow::Break(()) => Projection::Stopped,
        ControlFlow::Continue(projected) => projected,
    })
}

fn finish_local_replay<Domain, Visitor, Raw>(
    selected: Selection<Domain, Visitor>,
    projected: Result<Projection, Raw>,
    map: fn(Raw) -> ModelProjectionError<Domain>,
) -> Result<Projection, ModelVisitError<Domain, Visitor>>
where
    Domain: Error + 'static,
    Visitor: Error + 'static,
{
    match selected.into_inner() {
        Some(crate::SelectedFailure::Failure(source)) => {
            drop(projected);
            Err(source)
        }
        Some(crate::SelectedFailure::Source(source)) => {
            drop(projected);
            Err(source.map_domain(|never| match never {}).into())
        }
        None => projected.map_err(|source| ModelVisitError::Model(map(source))),
    }
}

fn select_model_result<Domain: Error + 'static, Visitor: Error + 'static>(
    capture: &TypedFailureCapture,
    selected: &Selection<Domain, Visitor>,
    projected: Result<Projection, ModelProjectionError<Domain>>,
) -> ControlFlow<()> {
    match projected {
        Ok(projected) => projected.into(),
        Err(source) => {
            select_failure(capture, selected, || ModelVisitError::Model(source));
            ControlFlow::Break(())
        }
    }
}

pub(in crate::source) fn try_project_reported_direct_value<T, S>(
    context: &SourceContext<'_>,
    source: &S,
    consumer: &mut crate::ModelVisitor<'_>,
    report: &ModelErrorReporter<'_, T::Error>,
    adapter_bytes: usize,
) -> Option<Projection>
where
    T: SourceModel,
    S: SourceValue + ?Sized,
{
    // Without an enclosing root, the legacy operation returns its structured
    // protocol failure after its temporary scope has been released.
    if !RootScope::is_active()
        || T::SOURCE_CONTRACT != SourceContract::Direct
        || T::INHERITS_BUFFERED_OPERATION
    {
        return None;
    }
    let _scope = RootScope::enter();
    match context.local_source_checkpoint() {
        Ok(None) => return None,
        Ok(Some(ControlFlow::Break(()))) => return Some(Projection::Stopped),
        Ok(Some(ControlFlow::Continue(()))) => {}
        Err(source) => {
            let source = record_located(source);
            report(&mut || source.into());
            return Some(Projection::Stopped);
        }
    }
    let bytes = local_root_workspace_bytes::<Infallible>()
        .and_then(|bytes| {
            crate::checked_workspace_size(
                bytes,
                &[
                    adapter_bytes,
                    size_of::<RootScope>(),
                    size_of::<(
                        &SourceContext<'_>,
                        &S,
                        &mut crate::ModelVisitor<'_>,
                        &ModelErrorReporter<'_, T::Error>,
                    )>(),
                    size_of::<(
                        &mut RootDelivery<'_>,
                        &SourceContext<'_>,
                        &mut crate::ModelVisitor<'_>,
                        &ModelErrorReporter<'_, T::Error>,
                    )>(),
                    size_of::<crate::SourceNode<'_>>(),
                    size_of::<&mut dyn FnMut() -> ControlFlow<()>>(),
                    size_of::<Option<Result<Projection, Located>>>(),
                    size_of::<Result<ControlFlow<(), Projection>, Located>>(),
                ],
            )
        })
        .map_err(record_located);
    let projected = bytes.and_then(|bytes| {
        context.with_local_scratch(
            bytes,
            || {
                if crate::traversal::projection_checkpoint_located()?.is_break() {
                    return Ok(Projection::Stopped);
                }
                let projected = try_root_protocol_located(|accept| {
                    Ok::<_, Infallible>(source.visit_source_root(&mut |node| {
                        accept(&mut || {
                            visit_with_reported_action(
                                context,
                                node,
                                crate::source::model_projection::direct::<T>,
                                consumer,
                                report,
                            )
                        })
                    }))
                });
                match projected {
                    Ok(Ok(projected)) => Ok(projected),
                    Ok(Err(never)) => match never {},
                    Err(source) => Err(source),
                }
            },
            record_located,
        )
    });
    Some(match projected {
        Ok(ControlFlow::Continue(projected)) => projected,
        Ok(ControlFlow::Break(())) => Projection::Stopped,
        Err(source) => {
            report(&mut || source.into());
            Projection::Stopped
        }
    })
}
