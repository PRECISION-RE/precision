use std::{cell::Cell, ops::ControlFlow};

use super::acquisition_failure::AcquisitionFailure;
use super::{BufferedConsumption, BufferedSource};
use crate::source::container_projection::{
    with_consumption_source_root_in, with_locally_acquired_source_root,
};
use crate::traversal::root_protocol::{
    local_node_root_bytes, run_local_node_root, try_root_protocol_with_context,
};
use crate::{BufferedSourceError, Projection, SourceContext, SourceValue};

/// Acquires one complete subtree while inheriting its scoped consumption operation.
///
/// # Errors
/// Original acquisition capability, refusal or producer protocol failure.
pub fn acquire_source<S: SourceValue + ?Sized>(
    source: &S,
    visitor: &mut dyn for<'scope> FnMut(BufferedSource<'scope>) -> ControlFlow<()>,
) -> Result<Projection, BufferedSourceError> {
    acquire_source_operation(None, source, None, visitor)
}

pub(in crate::source) fn acquire_source_in<S: SourceValue + ?Sized>(
    context: &SourceContext<'_>,
    source: &S,
    consumption: Option<BufferedConsumption>,
    visitor: &mut dyn for<'scope> FnMut(BufferedSource<'scope>) -> ControlFlow<()>,
) -> Result<Projection, BufferedSourceError> {
    acquire_source_operation(Some(context), source, consumption, visitor)
}

fn acquire_source_operation<S: SourceValue + ?Sized>(
    context: Option<&SourceContext<'_>>,
    source: &S,
    consumption: Option<BufferedConsumption>,
    visitor: &mut dyn for<'scope> FnMut(BufferedSource<'scope>) -> ControlFlow<()>,
) -> Result<Projection, BufferedSourceError> {
    let ControlFlow::Continue(_return_reservation) =
        crate::traversal::root_protocol::admit_return::<BufferedSourceError>(context)
            .map_err(|located| BufferedSourceError::from(located.cause))?
    else {
        return Ok(Projection::Stopped);
    };
    if let Some(context) = context {
        return super::owned_acquisition_delivery::deliver_acquired_source(
            context,
            source,
            consumption,
            visitor,
        );
    }
    let checked = try_root_protocol_with_context(context, |deliver| {
        let consumption = consumption.unwrap_or_else(|| source.buffered_consumption());
        acquire_with_consumption(context, source, consumption, &mut |acquired| {
            deliver(&mut || visitor(acquired))
        })
        .map(ControlFlow::from)
    });
    match checked {
        Ok(outcome) => outcome,
        Err(source) => Err(source.into()),
    }
}

/// Acquires one complete subtree for owned intermediate consumption.
///
/// # Errors
/// Original acquisition capability, refusal or producer protocol failure.
pub fn acquire_owned_source<S: SourceValue + ?Sized>(
    source: &S,
    visitor: &mut dyn for<'scope> FnMut(BufferedSource<'scope>) -> ControlFlow<()>,
) -> Result<Projection, BufferedSourceError> {
    acquire_owned_source_with_context(None, source, visitor)
}

pub(in crate::source) fn acquire_owned_source_with_context<S: SourceValue + ?Sized>(
    context: Option<&SourceContext<'_>>,
    source: &S,
    visitor: &mut dyn for<'scope> FnMut(BufferedSource<'scope>) -> ControlFlow<()>,
) -> Result<Projection, BufferedSourceError> {
    acquire_with_consumption(context, source, BufferedConsumption::Owned, visitor)
}

fn acquire_with_consumption<S: SourceValue + ?Sized>(
    context: Option<&SourceContext<'_>>,
    source: &S,
    consumption: BufferedConsumption,
    visitor: &mut dyn for<'scope> FnMut(BufferedSource<'scope>) -> ControlFlow<()>,
) -> Result<Projection, BufferedSourceError> {
    let ControlFlow::Continue(_return_reservation) =
        crate::traversal::root_protocol::admit_return::<BufferedSourceError>(context)
            .map_err(|located| BufferedSourceError::from(located.cause))?
    else {
        return Ok(Projection::Stopped);
    };
    if let Some(context) = context {
        return super::owned_acquisition_delivery::deliver_acquired_source(
            context,
            source,
            Some(consumption),
            visitor,
        );
    }
    visit_acquired_source(source, consumption, visitor)
}

pub(in crate::source) fn acquire_source_locally<
    S: SourceValue + ?Sized,
    const ADMIT_CONTAINER_ON_DELIVERY: bool,
>(
    context: &SourceContext<'_>,
    source: &S,
    consumption: Option<BufferedConsumption>,
    visitor: &mut dyn for<'scope> FnMut(BufferedSource<'scope>) -> ControlFlow<()>,
) -> Result<Projection, BufferedSourceError> {
    type Reply = Result<Projection, BufferedSourceError>;
    let _scope = crate::traversal::root_scope::RootScope::enter();
    let container_frame = if ADMIT_CONTAINER_ON_DELIVERY {
        0
    } else {
        crate::source::container_projection::scoped_consumption_root_frame_bytes()?
    };
    let receiver = size_of::<(
        &SourceContext<'_>,
        BufferedConsumption,
        &crate::TypedFailureCapture,
        &Cell<Option<BufferedSourceError>>,
        &mut dyn for<'scope> FnMut(BufferedSource<'scope>) -> ControlFlow<()>,
    )>();
    let visiting = local_node_root_bytes::<crate::SourceVisitor<'_>>(receiver).and_then(|bytes| {
        crate::checked_workspace_size(
            bytes,
            &[
                size_of::<Cell<Option<BufferedSourceError>>>(),
                size_of::<BufferedConsumption>(),
                size_of::<crate::SourceNode<'_>>(),
                container_frame,
                // The delivered value ends before the provider's refusal is selected.
                super::acquisition_result::selection_or_delivery_bytes(size_of::<
                    BufferedSource<'_>,
                >())?,
            ],
        )
    });
    // The provider's refusal moves into the selected cause. The root
    // protocol receives only the provider's flow and checks cardinality.
    let terminal_checkpoint = size_of::<Option<Projection>>()
        + size_of::<Result<ControlFlow<()>, crate::ProjectionError>>();
    let transfer = terminal_checkpoint
        .max(size_of::<Option<Reply>>())
        .max(size_of::<
            Result<ControlFlow<(), Projection>, BufferedSourceError>,
        >()) as u64;
    let bytes =
        visiting
            .and_then(|visiting| {
                crate::checked_workspace_size(
                    visiting.max(transfer),
                    &[
                        size_of::<&SourceContext<'_>>(),
                        size_of::<&S>(),
                        size_of::<Option<BufferedConsumption>>(),
                        size_of::<
                            &mut dyn for<'scope> FnMut(BufferedSource<'scope>) -> ControlFlow<()>,
                        >(),
                        size_of::<crate::traversal::root_scope::RootScope>(),
                        context.local_scratch_guard_bytes(),
                        size_of::<Option<crate::TypedFailureCapture>>(),
                    ],
                )
            })
            .map_err(crate::traversal::root_scope::record_fault)?;
    let mut capture = None;
    let acquired = context.with_local_scratch(
        bytes,
        || {
            let capture = capture.insert(crate::TypedFailureCapture::new());
            let selected = Cell::new(None);
            let consumption = consumption.unwrap_or_else(|| source.buffered_consumption());
            let projected = visit_local_acquired_root::<S, ADMIT_CONTAINER_ON_DELIVERY>(
                context,
                source,
                consumption,
                visitor,
                |source| super::acquisition_result::select_failure(capture, &selected, source),
            );
            if let Some(source) = selected.take() {
                return Err(source);
            }
            match projected {
                Ok(projected) => Ok(projected),
                Err(source) => match capture.capture() {
                    Ok(true) => Err(source.cause.into()),
                    Ok(false) => Ok(Projection::Stopped),
                    Err(prior) => Err(prior.into()),
                },
            }
        },
        BufferedSourceError::from,
    )?;
    Ok(match acquired {
        ControlFlow::Break(()) => Projection::Stopped,
        ControlFlow::Continue(projected) => projected,
    })
}

type AcquiredReceiver<'call> =
    dyn for<'scope> FnMut(BufferedSource<'scope>) -> ControlFlow<()> + 'call;
type AcquisitionReporter<'call> = dyn FnMut(BufferedSourceError) -> ControlFlow<()> + 'call;

/// Slot for delivery or a producer refusal. A refusal is selected after delivery returns.
pub(in crate::source) fn local_acquisition_delivery_bytes() -> usize {
    let selecting =
        size_of::<BufferedSourceError>() + size_of::<Result<bool, crate::ProjectionError>>();
    selecting.max(size_of::<BufferedSource<'_>>())
}

/// Active acquisition state when one enclosing model visit owns the selected cause.
pub(in crate::source) fn local_acquisition_reported_bytes<S: ?Sized>()
-> Result<u64, crate::ProjectionError> {
    let receiver = size_of::<(
        &SourceContext<'_>,
        BufferedConsumption,
        &mut AcquiredReceiver<'_>,
        &mut AcquisitionReporter<'_>,
    )>();
    let delivering =
        local_node_root_bytes::<crate::SourceVisitor<'_>>(receiver).and_then(|bytes| {
            crate::checked_workspace_size(
                bytes,
                &[
                    size_of::<crate::SourceNode<'_>>(),
                    local_acquisition_delivery_bytes(),
                    // The context and visitor are now in the root receiver.
                    // The original source and reporter still belong to its caller.
                    size_of::<(&S, &mut AcquisitionReporter<'_>)>(),
                ],
            )
        })?;
    let finish = size_of::<Result<Projection, crate::traversal::root_scope::Located>>()
        + size_of::<&mut AcquisitionReporter<'_>>();
    let entering = size_of::<Result<ControlFlow<()>, crate::ProjectionError>>()
        + size_of::<(
            &SourceContext<'_>,
            &S,
            &mut AcquiredReceiver<'_>,
            &mut AcquisitionReporter<'_>,
        )>();
    crate::checked_workspace_size(
        delivering.max(finish.max(entering) as u64),
        &[size_of::<crate::traversal::root_scope::RootScope>()],
    )
}

/// Runs the original acquisition inside an admitted model visit.
/// The caller owns both the acquisition workspace and the selected cause slot.
pub(in crate::source) fn acquire_source_in_reported_frame<S: SourceValue + ?Sized>(
    context: &SourceContext<'_>,
    source: &S,
    visitor: &mut AcquiredReceiver<'_>,
    report: &mut AcquisitionReporter<'_>,
) -> Projection {
    let _scope = crate::traversal::root_scope::RootScope::enter();
    match context.require_local_source_checkpoint() {
        Ok(ControlFlow::Continue(())) => {}
        Ok(ControlFlow::Break(())) => return Projection::Stopped,
        Err(source) => {
            let _ = report(source.into());
            return Projection::Stopped;
        }
    }
    let consumption = source.buffered_consumption();
    match visit_local_acquired_root::<S, true>(context, source, consumption, visitor, &mut *report)
    {
        Ok(projected) => projected,
        Err(source) => {
            let _ = report(source.cause.into());
            Projection::Stopped
        }
    }
}

fn visit_local_acquired_root<S: SourceValue + ?Sized, const ADMIT_CONTAINER_ON_DELIVERY: bool>(
    context: &SourceContext<'_>,
    source: &S,
    consumption: BufferedConsumption,
    visitor: &mut AcquiredReceiver<'_>,
    mut report: impl FnMut(BufferedSourceError) -> ControlFlow<()>,
) -> Result<Projection, crate::traversal::root_scope::Located> {
    run_local_node_root(|root| {
        let produced = source.visit_buffered_source_root(&mut |node| {
            let mut receive = |node: crate::SourceNode<'_>| {
                root.deliver_admitted(|| {
                    visitor(BufferedSource::with_consumption(node, consumption))
                })
            };
            let normalized = if ADMIT_CONTAINER_ON_DELIVERY {
                with_locally_acquired_source_root(context, node, consumption, &mut receive)
            } else {
                with_consumption_source_root_in(
                    Some(context),
                    node,
                    consumption,
                    true,
                    &mut receive,
                )
            };
            match normalized {
                Ok(flow) => flow,
                Err(source) => report(source),
            }
        });
        match produced {
            Ok(flow) => flow,
            Err(source) => report(source),
        }
    })
}

fn visit_acquired_source<S: SourceValue + ?Sized>(
    source: &S,
    consumption: BufferedConsumption,
    visitor: &mut dyn for<'scope> FnMut(BufferedSource<'scope>) -> ControlFlow<()>,
) -> Result<Projection, BufferedSourceError> {
    let checked = try_root_protocol_with_context(None, |deliver| {
        let ControlFlow::Continue(mut failure) = AcquisitionFailure::new(None)? else {
            return Ok(ControlFlow::Break(()));
        };
        let produced =
            source.visit_buffered_source_root(&mut |node| match with_consumption_source_root_in(
                None,
                node,
                consumption,
                true,
                &mut |node| {
                    deliver(&mut || visitor(BufferedSource::with_consumption(node, consumption)))
                },
            ) {
                Ok(flow) => flow,
                Err(error) => {
                    failure.cause = Some(error);
                    ControlFlow::Break(())
                }
            });
        match failure.cause {
            Some(error) => Err(error),
            None => produced,
        }
    });
    match checked {
        Ok(outcome) => outcome,
        Err(source) => Err(source.into()),
    }
}
