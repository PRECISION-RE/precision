use std::{cell::RefCell, convert::Infallible, error::Error, ops::ControlFlow};

use crate::traversal::root_protocol::RootDelivery;
use crate::{ModelProjectionError, Projection, SourceContext, WireValue};

use super::ModelVisitor;

pub(super) type ModelAction<Source, Domain> =
    fn(
        &crate::ModelOperation<'_, '_, '_, ModelProjectionError<Domain>>,
        Source,
        &mut ModelVisitor<'_>,
    ) -> Result<Projection, ModelProjectionError<Domain>>;

pub(super) type ModelProducerState<'context, 'account, 'consumer, 'visitor, Source, Domain> = (
    &'context SourceContext<'account>,
    Source,
    ModelAction<Source, Domain>,
    &'consumer mut ModelVisitor<'visitor>,
    &'context crate::TypedFailureCapture,
    &'context RefCell<Option<crate::SelectedFailure<ModelProjectionError<Domain>>>>,
);

type DeliveryState<'call, 'account, 'delivery, 'visitor> = (
    &'call mut RootDelivery<'delivery>,
    &'call mut ModelVisitor<'visitor>,
    &'call SourceContext<'account>,
);

type ConsumeState<'call, 'visitor> = (&'call mut ModelVisitor<'visitor>, &'call dyn WireValue);

type ReporterState<'call, Domain> = (
    &'call crate::TypedFailureCapture,
    &'call RefCell<Option<crate::SelectedFailure<ModelProjectionError<Domain>>>>,
);

fn reporter<Domain: Error + 'static>(
    (capture, selected): ReporterState<'_, Domain>,
) -> impl Fn(&mut dyn FnMut() -> ModelProjectionError<Domain>) + '_ {
    move |construct| crate::select_failure(capture, selected, construct)
}

fn reporter_sizes<'call, Domain: Error + 'static, Callback, Constructor>(
    _: Constructor,
) -> Result<(u64, u64), crate::ProjectionError>
where
    Constructor: FnOnce(ReporterState<'call, Domain>) -> Callback,
{
    // TODO: Admit selector attempt, deferred mapping and return carriers for every reporting path.
    let resident = const {
        crate::checked_workspace_size(
            0,
            &[
                size_of::<Callback>(),
                size_of::<crate::ModelOperation<'_, '_, '_, ModelProjectionError<Domain>>>(),
                size_of::<&mut dyn FnMut() -> ModelProjectionError<Domain>>(),
                size_of::<ModelProjectionError<Domain>>(),
            ],
        )
    }?;
    let setup = const {
        crate::checked_workspace_size(
            0,
            &[
                size_of::<Constructor>(),
                size_of::<ReporterState<'call, Domain>>(),
                size_of::<ReporterState<'call, Domain>>(),
                size_of::<fn(ReporterState<'call, Domain>) -> Callback>(),
                size_of::<Callback>(),
            ],
        )
    }?;
    Ok((resident, setup))
}

fn consume<'call, 'visitor: 'call>(
    state: ConsumeState<'call, 'visitor>,
) -> impl FnMut() -> ControlFlow<()> + 'call {
    move || (state.0)(state.1)
}

fn deliver<'call, 'account: 'call, 'delivery: 'call, 'visitor: 'call>(
    state: DeliveryState<'call, 'account, 'delivery, 'visitor>,
) -> impl FnMut(&dyn WireValue) -> ControlFlow<()> + 'call {
    move |value| {
        let bytes = match consume_frame_bytes(consume) {
            Ok(bytes) => bytes,
            Err(source) => {
                crate::traversal::root_scope::record_located(source);
                return ControlFlow::Break(());
            }
        };
        let frame = match reserve(state.2, bytes) {
            ControlFlow::Continue(frame) => frame,
            ControlFlow::Break(()) => return ControlFlow::Break(()),
        };
        let bytes = match consume_setup_bytes(consume) {
            Ok(bytes) => bytes,
            Err(source) => {
                crate::traversal::root_scope::record_located(source);
                return ControlFlow::Break(());
            }
        };
        let setup = match reserve(state.2, bytes) {
            ControlFlow::Continue(setup) => setup,
            ControlFlow::Break(()) => return ControlFlow::Break(()),
        };
        let mut consume = consume((&mut *state.1, value));
        drop(setup);
        if !matches!(
            crate::traversal::projection_checkpoint_located(),
            Ok(ControlFlow::Continue(()))
        ) {
            return ControlFlow::Break(());
        }
        let outcome = (state.0)(&mut consume);
        drop(consume);
        drop(frame);
        match crate::traversal::projection_checkpoint_located() {
            Ok(ControlFlow::Continue(())) => outcome,
            Ok(ControlFlow::Break(())) | Err(_) => ControlFlow::Break(()),
        }
    }
}

fn reserve<'account>(
    context: &SourceContext<'account>,
    bytes: u64,
) -> ControlFlow<(), crate::ScratchGrant<'account>> {
    let frame = context
        .reserve(1, bytes)
        .map_err(|source| crate::traversal::root_scope::record_located(source.into()));
    match crate::traversal::projection_checkpoint_located() {
        Ok(ControlFlow::Continue(())) => match frame {
            Ok(frame) => ControlFlow::Continue(frame),
            Err(_) => ControlFlow::Break(()),
        },
        Ok(ControlFlow::Break(())) | Err(_) => ControlFlow::Break(()),
    }
}

fn consume_setup_bytes<'call, 'visitor: 'call, Callback, Constructor>(
    _: Constructor,
) -> Result<u64, crate::ProjectionError>
where
    Constructor: FnOnce(ConsumeState<'call, 'visitor>) -> Callback,
{
    const {
        crate::checked_workspace_size(
            0,
            &[
                size_of::<Constructor>(),
                size_of::<ConsumeState<'call, 'visitor>>(),
                size_of::<ConsumeState<'call, 'visitor>>(),
                size_of::<fn(ConsumeState<'call, 'visitor>) -> Callback>(),
                size_of::<Callback>(),
            ],
        )
    }
}

fn consume_frame_bytes<'call, 'visitor: 'call, Callback, Constructor>(
    _: Constructor,
) -> Result<u64, crate::ProjectionError>
where
    Constructor: FnOnce(ConsumeState<'call, 'visitor>) -> Callback,
{
    const {
        crate::checked_workspace_size(
            0,
            &[
                size_of::<Callback>(),
                size_of::<&mut dyn FnMut() -> ControlFlow<()>>(),
                size_of::<ControlFlow<()>>(),
                size_of::<ControlFlow<()>>(),
            ],
        )
    }
}

pub(super) fn delivery_bytes<
    'call,
    'account: 'call,
    'delivery: 'call,
    'visitor: 'call,
    Callback,
    Constructor,
>(
    _: Constructor,
) -> Result<usize, crate::ProjectionError>
where
    Constructor: FnOnce(DeliveryState<'call, 'account, 'delivery, 'visitor>) -> Callback,
{
    let callback = const {
        crate::checked_workspace_size(
            0,
            &[
                size_of::<Callback>(),
                size_of::<&dyn WireValue>(),
                size_of::<ControlFlow<()>>(),
                size_of::<Result<u64, crate::ProjectionError>>(),
                size_of::<Result<u64, crate::ProjectionError>>(),
                size_of::<Result<crate::ScratchGrant<'account>, crate::ScratchRefusal>>(),
                size_of::<
                    Result<crate::ScratchGrant<'account>, crate::traversal::root_scope::Located>,
                >(),
                size_of::<ControlFlow<(), crate::ScratchGrant<'account>>>(),
                size_of::<ControlFlow<(), crate::ScratchGrant<'account>>>(),
                size_of::<crate::ScratchGrant<'account>>(),
                size_of::<crate::ScratchGrant<'account>>(),
            ],
        )
    }?;
    usize::try_from(callback).map_err(|_| crate::ProjectionError::WorkspaceSizeOverflow)
}

fn delivery_setup_bytes<
    'call,
    'account: 'call,
    'delivery: 'call,
    'visitor: 'call,
    Callback,
    Constructor,
>(
    _: Constructor,
) -> Result<u64, crate::ProjectionError>
where
    Constructor: FnOnce(DeliveryState<'call, 'account, 'delivery, 'visitor>) -> Callback,
{
    const {
        crate::checked_workspace_size(
            0,
            &[
                size_of::<Constructor>(),
                size_of::<DeliveryState<'call, 'account, 'delivery, 'visitor>>(),
                size_of::<DeliveryState<'call, 'account, 'delivery, 'visitor>>(),
                size_of::<fn(DeliveryState<'call, 'account, 'delivery, 'visitor>) -> Callback>(),
                size_of::<Callback>(),
            ],
        )
    }
}

pub(super) fn producer<
    'context,
    'account: 'context,
    'consumer: 'context,
    'visitor: 'context,
    Source: 'context,
    Domain: Error + 'static,
>(
    state: ModelProducerState<'context, 'account, 'consumer, 'visitor, Source, Domain>,
) -> impl FnOnce(&mut RootDelivery<'_>) -> Result<ControlFlow<()>, Infallible> + 'context {
    move |delivery| {
        let (context, source, operation, consumer, capture, selected) = state;
        let bytes = match delivery_setup_bytes(deliver).and_then(|bytes| {
            let (_, reporter_setup) = reporter_sizes::<Domain, _, _>(reporter::<Domain>)?;
            bytes
                .checked_add(reporter_setup)
                .ok_or(crate::ProjectionError::WorkspaceSizeOverflow)
        }) {
            Ok(bytes) => bytes,
            Err(source) => {
                crate::traversal::root_scope::record_located(source);
                return Ok(ControlFlow::Break(()));
            }
        };
        let setup = match reserve(context, bytes) {
            ControlFlow::Continue(setup) => setup,
            ControlFlow::Break(()) => return Ok(ControlFlow::Break(())),
        };
        let mut visitor = deliver((delivery, consumer, context));
        let report = reporter((capture, selected));
        let operation_view = crate::ModelOperation::checked(context, &report);
        drop(setup);
        if !matches!(
            crate::traversal::projection_checkpoint_located(),
            Ok(ControlFlow::Continue(()))
        ) {
            return Ok(ControlFlow::Break(()));
        }
        match operation(&operation_view, source, &mut visitor) {
            Ok(outcome) => Ok(outcome.into()),
            Err(source) => {
                crate::select_failure(capture, selected, || source);
                Ok(ControlFlow::Break(()))
            }
        }
    }
}

pub(super) fn callback_bytes<Domain: Error + 'static>() -> Result<usize, crate::ProjectionError> {
    let delivery = delivery_bytes(deliver)?;
    let (reporter, _) = reporter_sizes::<Domain, _, _>(reporter::<Domain>)?;
    let reporter =
        usize::try_from(reporter).map_err(|_| crate::ProjectionError::WorkspaceSizeOverflow)?;
    delivery
        .checked_add(reporter)
        .ok_or(crate::ProjectionError::WorkspaceSizeOverflow)
}
