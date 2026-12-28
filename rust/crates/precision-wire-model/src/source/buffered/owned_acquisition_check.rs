use std::{cell::Cell, ops::ControlFlow};

use crate::traversal::root_protocol::{RootDelivery, try_root_protocol_from_state_in};
use crate::traversal::root_scope::Located;
use crate::{BufferedSourceError, Projection, SourceContext, SourceNode, SourceValue};

struct CheckProducer<'call, 'source> {
    source: &'source dyn SourceValue,
    capture: &'call crate::TypedFailureCapture,
    selected: &'call Cell<Option<BufferedSourceError>>,
}

impl CheckProducer<'_, '_> {
    fn inspect(&self, visitor: &mut crate::SourceVisitor<'_>) -> ControlFlow<()> {
        match self.source.visit_buffered_source_root(visitor) {
            Ok(flow) => flow,
            Err(source) => {
                super::acquisition_result::select_failure(self.capture, self.selected, source)
            }
        }
    }
}

struct CheckRoot<'call, 'delivery> {
    delivery: &'call mut RootDelivery<'delivery>,
}

fn continue_root() -> ControlFlow<()> {
    ControlFlow::Continue(())
}

fn check_root<'call, 'delivery: 'call>(
    state: CheckRoot<'call, 'delivery>,
) -> impl FnMut(SourceNode<'_>) -> ControlFlow<()> + 'call {
    move |_| {
        let mut consume: fn() -> ControlFlow<()> = continue_root;
        (state.delivery)(&mut consume)
    }
}

fn delivery_bytes<'call, 'delivery: 'call, Callback, Constructor>(
    _: Constructor,
) -> Result<usize, crate::ProjectionError>
where
    Constructor: FnOnce(CheckRoot<'call, 'delivery>) -> Callback,
{
    let bytes = crate::checked_workspace_size(
        0,
        &[
            size_of::<Constructor>(),
            size_of::<CheckRoot<'call, 'delivery>>(),
            size_of::<Callback>(),
            size_of::<fn(CheckRoot<'call, 'delivery>) -> Callback>(),
            size_of::<SourceNode<'_>>(),
            size_of::<fn() -> ControlFlow<()>>(),
            size_of::<&mut dyn FnMut() -> ControlFlow<()>>(),
            size_of::<ControlFlow<()>>(),
        ],
    )?;
    usize::try_from(bytes).map_err(|_| crate::ProjectionError::WorkspaceSizeOverflow)
}

fn check_producer<'call, 'source: 'call>(
    state: CheckProducer<'call, 'source>,
) -> impl FnOnce(&mut RootDelivery<'_>) -> Result<ControlFlow<()>, BufferedSourceError> + 'call {
    move |delivery| {
        let mut callback = check_root(CheckRoot { delivery });
        Ok(state.inspect(&mut callback))
    }
}

fn caller_bytes<'call, 'source: 'call, Producer, Constructor>(
    _: Constructor,
) -> Result<u64, crate::ProjectionError>
where
    Constructor: FnOnce(CheckProducer<'call, 'source>) -> Producer,
{
    crate::checked_workspace_size(
        0,
        &[
            size_of::<Constructor>(),
            size_of::<CheckProducer<'call, 'source>>(),
            size_of::<CheckProducer<'call, 'source>>(),
            size_of::<fn(CheckProducer<'call, 'source>) -> Producer>(),
            size_of::<crate::TypedFailureCapture>(),
            size_of::<Cell<Option<BufferedSourceError>>>(),
            super::acquisition_result::selection_bytes()?,
            size_of::<(
                &SourceContext<'_>,
                &dyn SourceValue,
                crate::ScratchGrant<'_>,
            )>(),
            size_of::<(
                &SourceContext<'_>,
                &dyn SourceValue,
                crate::ScratchGrant<'_>,
            )>(),
            size_of::<
                fn(
                    &crate::TypedFailureCapture,
                    (
                        &SourceContext<'_>,
                        &dyn SourceValue,
                        crate::ScratchGrant<'_>,
                    ),
                ) -> Result<Projection, BufferedSourceError>,
            >(),
            size_of::<Result<Projection, crate::TypedFailureBoundaryError<BufferedSourceError>>>(),
            size_of::<Result<Result<Projection, BufferedSourceError>, Located>>(),
            size_of::<Result<Result<Projection, BufferedSourceError>, Located>>(),
            size_of::<Result<Projection, BufferedSourceError>>(),
            size_of::<Result<Projection, BufferedSourceError>>(),
            size_of::<Result<usize, crate::ProjectionError>>(),
            size_of::<usize>(),
            size_of::<crate::ScratchGrant<'_>>(),
            size_of::<crate::traversal::root_scope::RootScope>(),
        ],
    )
}

pub(super) fn owned_check_bytes() -> Result<u64, crate::ProjectionError> {
    caller_bytes(check_producer)
}

pub(in crate::source) fn check_owned_source_locally<E>(
    context: &SourceContext<'_>,
    source: &dyn SourceValue,
    projection: fn(crate::ProjectionError) -> E,
    acquisition: fn(BufferedSourceError) -> E,
) -> Result<Projection, E> {
    use crate::traversal::root_protocol::{
        reported_local_node_root_bytes, run_reported_local_node_root,
    };
    use crate::traversal::root_scope::{RootScope, record_fault};
    use crate::{ProjectionError, TypedFailureCapture};

    let _scope = RootScope::enter();
    let terminal_checkpoint =
        size_of::<Option<Projection>>() + size_of::<Result<ControlFlow<()>, ProjectionError>>();
    // The original acquisition outcome moves through the provider reply.
    // Only its completed projection stays live during the final checkpoint.
    let reply = terminal_checkpoint
        .max(size_of::<Option<Result<Projection, E>>>())
        .max(size_of::<Result<ControlFlow<(), Projection>, E>>());
    let resident = crate::checked_workspace_size(
        0,
        &[
            context.local_scratch_guard_bytes(),
            size_of::<RootScope>(),
            size_of::<Option<TypedFailureCapture>>(),
            size_of::<(
                &SourceContext<'_>,
                fn(ProjectionError) -> E,
                fn(BufferedSourceError) -> E,
            )>(),
        ],
    )
    .map_err(record_fault)
    .map_err(projection)?;
    // The provider returns its own failure. Root delivery and cause
    // selection finish before the result leaves the source account.
    let root =
        reported_local_node_root_bytes::<crate::SourceVisitor<'_>, BufferedSourceError>(size_of::<
            SourceNode<'_>,
        >(
        ))
        .and_then(|bytes| crate::checked_workspace_size(bytes, &[size_of::<&dyn SourceValue>()]))
        .map_err(record_fault)
        .map_err(projection)?;
    let select = size_of::<BufferedSourceError>() + size_of::<Result<bool, ProjectionError>>();
    let start =
        size_of::<&dyn SourceValue>() + size_of::<Result<ControlFlow<()>, ProjectionError>>();
    let callback = root.max(reply.max(select).max(start) as u64);
    let mut capture = None;
    let checked = context.with_local_scratch_phases(
        resident,
        callback,
        || {
            let capture = capture.insert(TypedFailureCapture::new());
            if context
                .require_local_source_checkpoint()
                .map_err(record_fault)
                .map_err(projection)?
                .is_break()
            {
                return Ok(Projection::Stopped);
            }
            let proposed = run_reported_local_node_root(move |root| {
                source.visit_buffered_source_root(&mut |_| root.deliver_admitted(continue_root))
            });
            let checked = match proposed {
                Err(located) => return Err(acquisition(located.cause.into())),
                Ok(Ok(projection)) => projection,
                Ok(Err(source)) => match capture.capture() {
                    Ok(true) => return Err(acquisition(source)),
                    Ok(false) => Projection::Stopped,
                    Err(protocol) => return Err(acquisition(protocol.into())),
                },
            };
            if context
                .require_local_source_checkpoint()
                .map_err(record_fault)
                .map_err(projection)?
                .is_break()
            {
                return Ok(Projection::Stopped);
            }
            Ok(checked)
        },
        projection,
    )?;
    Ok(match checked {
        ControlFlow::Continue(projected) => projected,
        ControlFlow::Break(()) => Projection::Stopped,
    })
}

pub(super) fn check_owned_source(
    context: &SourceContext<'_>,
    source: &dyn SourceValue,
) -> Result<Projection, BufferedSourceError> {
    if crate::projection_checkpoint()?.is_break() {
        return Ok(Projection::Stopped);
    }
    let _scope = crate::traversal::root_scope::RootScope::enter();
    let bytes = owned_check_bytes().map_err(crate::traversal::root_scope::record_fault)?;
    let frame = context.reserve(1, bytes);
    if crate::projection_checkpoint()?.is_break() {
        return Ok(Projection::Stopped);
    }
    let frame = frame.map_err(crate::ProjectionError::from)?;
    crate::with_typed_failure_state((context, source, frame), check_scoped).map_err(|error| {
        match error {
            crate::TypedFailureBoundaryError::Operation(source) => source,
            crate::TypedFailureBoundaryError::Unreported => {
                BufferedSourceError::UnreportedTypedFailure
            }
        }
    })
}

fn check_scoped(
    capture: &crate::TypedFailureCapture,
    (context, source, frame): (
        &SourceContext<'_>,
        &dyn SourceValue,
        crate::ScratchGrant<'_>,
    ),
) -> Result<Projection, BufferedSourceError> {
    let selected = Cell::new(None);
    let result = match delivery_bytes(check_root) {
        Ok(bytes) => try_root_protocol_from_state_in(
            context,
            CheckProducer {
                source,
                capture,
                selected: &selected,
            },
            check_producer,
            bytes,
        ),
        Err(source) => Err(crate::traversal::root_scope::record_located(source)),
    };
    super::acquisition_result::finish_acquisition(result, frame, capture, &selected)
}
