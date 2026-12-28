use std::cell::RefCell;
use std::convert::Infallible;
use std::ops::ControlFlow;

use precision_project_format::{
    CanonicalStoredRoot, EmissionMode, ModelSourceError, SourceDocument, SourceError,
    StoredRootError, open_stored_root_checked,
};
use precision_resource_bounds::{MemoryReservation, ResourceAdmission, ScopedMemory};
use precision_wire_model::{Projection, SourceModel, WireValue};

use super::super::emission::checked_emission_failure_with;
use super::read_refusal::ReplayRefusal;
use super::{
    consumer_stop::ConsumerStop, replay_source_failure, row_failure, source_failure,
    source_inspection_failure,
};
use crate::derived::error::{StoredModelRefusal, StoredRowCausePreparation};
use crate::{DerivedError, JournalError};

pub(in crate::derived::storage) fn prepare_model_cause<E, A>(
    memory: &ScopedMemory<'_, A>,
    capture: &precision_wire_model::TypedFailureCapture,
    traversal: precision_wire_model::SourceDiagnosticTraversal<E>,
) -> Result<ControlFlow<(), crate::derived::error::StoredRowCausePreparation<E>>, DerivedError>
where
    E: std::error::Error + Send + Sync + 'static,
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    prepare_model_cause_as::<_, _, DerivedError>(memory, capture, traversal)
}

pub(super) fn prepare_model_cause_as<E, A, Refusal>(
    memory: &ScopedMemory<'_, A>,
    capture: &precision_wire_model::TypedFailureCapture,
    traversal: precision_wire_model::SourceDiagnosticTraversal<E>,
) -> Result<ControlFlow<(), StoredRowCausePreparation<E>>, Refusal>
where
    E: std::error::Error + Send + Sync + 'static,
    A: ResourceAdmission + ?Sized,
    Refusal: ReplayRefusal<A::Error>,
{
    type Selection<Refusal> = RefCell<Option<Refusal>>;
    fn select<E: std::error::Error + Send + Sync + 'static, Refusal: ReplayRefusal<E>>(
        (selection, capture): &mut (
            &Selection<Refusal>,
            &precision_wire_model::TypedFailureCapture,
        ),
        failure: crate::derived::error::StoredRowCausePreparationError<E>,
    ) {
        capture.retain_failure(selection, || Refusal::from(failure), Refusal::from);
    }
    fn select_admission<E: std::error::Error + Send + Sync + 'static, Refusal: ReplayRefusal<E>>(
        (selection, capture): &mut (
            &Selection<Refusal>,
            &precision_wire_model::TypedFailureCapture,
        ),
        failure: E,
    ) {
        capture.retain_failure(selection, || Refusal::admission(failure), Refusal::from);
    }
    fn checkpoint<Refusal: From<precision_wire_model::ProjectionError>>(
        (selection, capture): &mut (
            &Selection<Refusal>,
            &precision_wire_model::TypedFailureCapture,
        ),
    ) -> ControlFlow<()> {
        match precision_wire_model::projection_checkpoint() {
            Ok(flow) => flow,
            Err(source) => {
                capture.retain_failure(selection, || Refusal::from(source), Refusal::from);
                ControlFlow::Break(())
            }
        }
    }

    let bytes = StoredRowCausePreparation::<E>::bootstrap_bytes::<A>()?;
    let selection = Selection::<Refusal>::default();
    let mut state = (&selection, capture);
    let bootstrap =
        memory.reserve_with_failure(bytes, &mut state, select_admission::<A::Error, Refusal>);
    if let Some(failure) = selection.borrow_mut().take() {
        return Err(failure);
    }
    if precision_wire_model::projection_checkpoint()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let Some(bootstrap) = bootstrap else {
        return Ok(ControlFlow::Break(()));
    };
    let prepared = StoredRowCausePreparation::new_with_failure(
        memory,
        traversal,
        &mut state,
        select::<A::Error, Refusal>,
        checkpoint,
    );
    let failure = selection.into_inner();
    drop(bootstrap);
    if let Some(failure) = failure {
        return Err(failure);
    }
    if precision_wire_model::projection_checkpoint()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    Ok(match prepared {
        Some(prepared) => ControlFlow::Continue(prepared),
        None => ControlFlow::Break(()),
    })
}

/// Validates and consumes a stored source under the original account and checkpoint.
pub(crate) fn with_row_checked<Root, A, Visitor>(
    bytes: &[u8],
    memory: &ScopedMemory<'_, A>,
    checkpoint: &dyn Fn() -> Result<(), JournalError>,
    visit: impl FnMut(
        &precision_wire_model::SourceContext<'_>,
        &dyn WireValue,
    ) -> Result<ControlFlow<()>, Visitor>,
) -> Result<ControlFlow<(), Result<(), Visitor>>, JournalError>
where
    Root: SourceModel,
    Root::Error: std::error::Error + Send + Sync + 'static,
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    with_checked_replay::<Root, A, Visitor, _>(
        bytes,
        memory,
        checkpoint,
        open_stored_checked::<Root, A>,
        visit,
    )
}

/// Replays the typed model of a canonical row already proved in the same stable snapshot.
pub(in crate::derived::storage) fn with_verified_row_replay<Root, A, Visitor>(
    bytes: &[u8],
    memory: &ScopedMemory<'_, A>,
    checkpoint: &dyn Fn() -> Result<(), JournalError>,
    visit: impl FnMut(
        &precision_wire_model::SourceContext<'_>,
        &dyn WireValue,
    ) -> Result<ControlFlow<()>, Visitor>,
) -> Result<ControlFlow<(), Result<(), Visitor>>, JournalError>
where
    Root: SourceModel,
    Root::Error: std::error::Error + Send + Sync + 'static,
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    with_checked_replay::<Root, A, Visitor, _>(
        bytes,
        memory,
        checkpoint,
        |bytes, memory, checkpoint| {
            SourceDocument::parse_checked(bytes, memory, checkpoint)
                .map_err(checked_replay_source_failure::<A>)
        },
        visit,
    )
}

fn with_checked_replay<'source, 'call, 'resources, Root, A, Visitor, Row>(
    bytes: &'source [u8],
    memory: &'call ScopedMemory<'resources, A>,
    checkpoint: &'call dyn Fn() -> Result<(), JournalError>,
    open: impl FnOnce(
        &'source [u8],
        &'call ScopedMemory<'resources, A>,
        &'call dyn Fn() -> Result<(), JournalError>,
    ) -> Result<ControlFlow<(), Row>, JournalError>,
    mut visit: impl FnMut(
        &precision_wire_model::SourceContext<'_>,
        &dyn WireValue,
    ) -> Result<ControlFlow<()>, Visitor>,
) -> Result<ControlFlow<(), Result<(), Visitor>>, JournalError>
where
    Root: SourceModel,
    Root::Error: std::error::Error + Send + Sync + 'static,
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
    Row: RowReplay<Root, A>,
{
    if crate::derived::checked_checkpoint(&mut || checkpoint())?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    // A returned failure moves into the vacant consumer slot. There is no
    // live consumer result from a previous delivery.
    let consumer_reply =
        size_of::<Option<Visitor>>().max(size_of::<Result<ControlFlow<()>, Visitor>>());
    let frame = memory
        .checked_bytes(consumer_reply as u64, size_of_val(&visit) as u64)
        .and_then(|bytes| {
            memory.checked_bytes(
                bytes,
                size_of::<precision_resource_bounds::MemoryReservation<'_, '_, A>>() as u64,
            )
        });
    if crate::derived::projection_entry()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let frame = frame.map_err(Into::<DerivedError>::into)?;
    let admission = memory.reserve(frame);
    if crate::derived::projection_entry()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let _frame = admission.map_err(Into::<DerivedError>::into)?;
    let ControlFlow::Continue(document) = open(bytes, memory, checkpoint)? else {
        return Ok(ControlFlow::Break(()));
    };
    if crate::derived::checked_checkpoint(&mut || checkpoint())?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let (handoff, reply) = replay_reply_bytes::<Root>();
    let source_frame = memory
        .checked_bytes(size_of::<Row>() as u64, reply as u64)
        .and_then(|bytes| {
            memory.checked_bytes(
                bytes,
                size_of::<precision_resource_bounds::MemoryReservation<'_, '_, A>>() as u64,
            )
        });
    if crate::derived::projection_entry()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let source_frame = source_frame.map_err(Into::<DerivedError>::into)?;
    let admission = memory.reserve(source_frame);
    if crate::derived::projection_entry()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let _source_frame = admission.map_err(Into::<DerivedError>::into)?;
    let mut failure = None;
    let mut consume =
        |context: &precision_wire_model::SourceContext<'_>, value: &dyn WireValue| match visit(
            context, value,
        ) {
            Ok(flow) => Ok(flow),
            Err(source) => {
                failure = Some(source);
                Err(ConsumerStop)
            }
        };
    if crate::derived::checked_checkpoint(&mut || checkpoint())?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let callback_frame = memory.checked_bytes(
        size_of_val(&consume) as u64,
        size_of::<precision_resource_bounds::MemoryReservation<'_, '_, A>>() as u64,
    );
    if crate::derived::projection_entry()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let callback_frame = callback_frame.map_err(Into::<DerivedError>::into)?;
    let admission = memory.reserve(callback_frame);
    if crate::derived::projection_entry()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let _callback_frame = admission.map_err(Into::<DerivedError>::into)?;
    let outcome = inspect_row_replay::<Root, A, Row>(&document, memory, handoff, &mut consume);
    drop(consume);
    match outcome {
        Ok(ControlFlow::Continue(true)) => {
            let cause = failure.ok_or(DerivedError::UnreportedSourceInspection)?;
            Ok(ControlFlow::Continue(Err(cause)))
        }
        Ok(ControlFlow::Continue(false)) => Ok(ControlFlow::Continue(Ok(()))),
        Ok(ControlFlow::Break(())) => Ok(ControlFlow::Break(())),
        Err(source) => Err(source),
    }
}

fn replay_reply_bytes<Root: SourceModel>() -> (usize, usize)
where
    Root::Error: std::error::Error + Send + Sync + 'static,
{
    // The raw model reply is consumed before the selected reply is checked
    // and returned. Both phases can use the reply capacity in this frame.
    let capture = size_of::<precision_wire_model::TypedFailureCapture>();
    let diagnostic = size_of::<crate::derived::error::StoredRowCausePreparation<Root::Error>>();
    let handoff = size_of::<Result<ControlFlow<(), bool>, JournalError>>()
        + size_of::<Result<ControlFlow<()>, precision_wire_model::ProjectionError>>();
    let checked_reply = handoff + capture + diagnostic;
    let boundary_reply = size_of::<
        Result<
            ControlFlow<(), bool>,
            precision_wire_model::TypedFailureBoundaryError<JournalError>,
        >,
    >() + capture;
    let reply = checked_reply
        .max(boundary_reply)
        .max(size_of::<Result<(), JournalError>>());
    (handoff, reply)
}

trait RowReplay<Root: SourceModel, A: ResourceAdmission + ?Sized> {
    fn replay_model(
        &self,
        visit: &mut impl FnMut(
            &precision_wire_model::SourceContext<'_>,
            &dyn WireValue,
        ) -> Result<ControlFlow<()>, ConsumerStop>,
    ) -> Result<Projection, ModelSourceError<A::Error, Root::Error, ConsumerStop, JournalError>>;
}

impl<Root: SourceModel, A: ResourceAdmission + ?Sized> RowReplay<Root, A>
    for CheckedRow<'_, '_, '_, A, Root>
{
    fn replay_model(
        &self,
        visit: &mut impl FnMut(
            &precision_wire_model::SourceContext<'_>,
            &dyn WireValue,
        ) -> Result<ControlFlow<()>, ConsumerStop>,
    ) -> Result<Projection, ModelSourceError<A::Error, Root::Error, ConsumerStop, JournalError>>
    {
        self.replay(visit)
    }
}

impl<Root: SourceModel, A: ResourceAdmission + ?Sized> RowReplay<Root, A>
    for SourceDocument<'_, '_, '_, A, JournalError>
{
    fn replay_model(
        &self,
        visit: &mut impl FnMut(
            &precision_wire_model::SourceContext<'_>,
            &dyn WireValue,
        ) -> Result<ControlFlow<()>, ConsumerStop>,
    ) -> Result<Projection, ModelSourceError<A::Error, Root::Error, ConsumerStop, JournalError>>
    {
        self.with_model_context::<Root, ConsumerStop>(visit)
    }
}

/// Visitor of the nodes of one row, stopped by its consumer.
type RowVisitor<'visitor> = &'visitor mut dyn FnMut(
    &precision_wire_model::SourceContext<'_>,
    &dyn WireValue,
) -> Result<ControlFlow<()>, ConsumerStop>;

type ReplayState<'call, 'resources, 'visitor, A, Row> = (
    &'call Row,
    &'call ScopedMemory<'resources, A>,
    &'call mut (
                   dyn FnMut(
        &precision_wire_model::SourceContext<'_>,
        &dyn WireValue,
    ) -> Result<ControlFlow<()>, ConsumerStop>
                       + 'visitor
               ),
    precision_resource_bounds::MemoryReservation<'call, 'resources, A>,
    u64,
);

fn inspect_row_replay<Root, A, Row>(
    document: &Row,
    memory: &ScopedMemory<'_, A>,
    handoff: usize,
    visitor: RowVisitor<'_>,
) -> Result<ControlFlow<(), bool>, JournalError>
where
    Root: SourceModel,
    Root::Error: std::error::Error + Send + Sync + 'static,
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
    Row: RowReplay<Root, A>,
{
    if precision_wire_model::projection_checkpoint()
        .map_err(DerivedError::from)?
        .is_break()
    {
        return Ok(ControlFlow::Break(()));
    }
    let preparation_bytes = precision_wire_model::checked_workspace_size(
        0,
        &[
            size_of::<RefCell<Option<DerivedError>>>(),
            size_of::<(
                &RefCell<Option<DerivedError>>,
                &precision_wire_model::TypedFailureCapture,
            )>(),
            size_of::<
                Result<
                    ControlFlow<(), crate::derived::error::StoredRowCausePreparation<Root::Error>>,
                    DerivedError,
                >,
            >(),
        ],
    )
    .map_err(DerivedError::from)?;
    let raw_reply = size_of::<
        Result<Projection, ModelSourceError<A::Error, Root::Error, ConsumerStop, JournalError>>,
    >();
    let frame_bytes = precision_wire_model::checked_workspace_size(
        preparation_bytes,
        &[
            // The boundary moves the state, including its reservation, into the replay.
            size_of::<ReplayState<'_, '_, '_, A, Row>>(),
            size_of::<&mut RowVisitor<'_>>(),
            size_of::<
                for<'capture> fn(
                    &'capture precision_wire_model::TypedFailureCapture,
                    ReplayState<'_, '_, '_, A, Row>,
                ) -> Result<ControlFlow<(), bool>, JournalError>,
            >(),
            raw_reply.saturating_sub(handoff),
        ],
    )
    .map_err(DerivedError::from)?;
    let frame = memory.reserve(frame_bytes);
    if precision_wire_model::projection_checkpoint()
        .map_err(DerivedError::from)?
        .is_break()
    {
        return Ok(ControlFlow::Break(()));
    }
    let frame = frame.map_err(Into::<DerivedError>::into)?;
    let outcome = precision_wire_model::with_typed_failure_state(
        (document, memory, visitor, frame, preparation_bytes),
        inspect_row_replay_operation::<Root, A, Row>,
    )
    .map_err(|error| match error {
        precision_wire_model::TypedFailureBoundaryError::Operation(source) => source,
        precision_wire_model::TypedFailureBoundaryError::Unreported => {
            DerivedError::UnreportedSourceInspection.into()
        }
    });
    // The selected original reply owns this phase. Widen a projection
    // refusal only after selecting the successful reply branch.
    let checkpoint = precision_wire_model::projection_checkpoint();
    match outcome {
        Err(source) => Err(source),
        Ok(flow) => match checkpoint.map_err(DerivedError::from)? {
            ControlFlow::Continue(()) => Ok(flow),
            ControlFlow::Break(()) => Ok(ControlFlow::Break(())),
        },
    }
}

fn inspect_row_replay_operation<Root, A, Row>(
    capture: &precision_wire_model::TypedFailureCapture,
    (document, memory, mut visitor, mut frame, preparation_bytes): ReplayState<'_, '_, '_, A, Row>,
) -> Result<ControlFlow<(), bool>, JournalError>
where
    Root: SourceModel,
    Root::Error: std::error::Error + Send + Sync + 'static,
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
    Row: RowReplay<Root, A>,
{
    let ControlFlow::Continue(cause) = prepare_model_cause::<Root::Error, A>(
        memory,
        capture,
        Root::visit_source_failure_diagnostics,
    )?
    else {
        return Ok(ControlFlow::Break(()));
    };
    // The selected diagnostic owner outlives preparation. The setup reply does not.
    let released = frame.shrink(preparation_bytes);
    debug_assert!(released);
    let outcome = match document.replay_model(&mut visitor) {
        Ok(Projection::Completed) => Ok(ControlFlow::Continue(false)),
        Ok(Projection::Stopped) => Ok(ControlFlow::Break(())),
        Err(ModelSourceError::Visitor {
            source: ConsumerStop,
        }) => Ok(ControlFlow::Continue(true)),
        Err(ModelSourceError::Source { source }) => match capture.capture() {
            Ok(true) => Err(checked_replay_source_failure::<A>(source)),
            Ok(false) => Ok(ControlFlow::Break(())),
            Err(source) => Err(DerivedError::from(source).into()),
        },
        Err(ModelSourceError::Domain { source }) => match capture.capture() {
            Ok(true) => {
                let classification = Root::classify_source_failure(&source);
                Err(DerivedError::RetainedSourceInspection {
                    classification,
                    source: cause.retain(source),
                }
                .into())
            }
            Ok(false) => Ok(ControlFlow::Break(())),
            Err(source) => Err(DerivedError::from(source).into()),
        },
    };
    drop(frame);
    let checkpoint = precision_wire_model::projection_checkpoint();
    match outcome {
        Err(source) => Err(source),
        Ok(flow) => match checkpoint.map_err(DerivedError::from)? {
            ControlFlow::Continue(()) => Ok(flow),
            ControlFlow::Break(()) => Ok(ControlFlow::Break(())),
        },
    }
}

pub(in crate::derived::storage) fn checked_replay_source_failure<A>(
    source: SourceError<A::Error, Infallible, JournalError>,
) -> JournalError
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    checked_replay_source_failure_with::<A, _>(source, std::convert::identity)
}

fn checked_replay_source_failure_with<A, C>(
    source: SourceError<A::Error, Infallible, C>,
    checkpoint: impl FnOnce(C) -> JournalError,
) -> JournalError
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
    C: std::error::Error + 'static,
{
    match source.separate_checkpoint() {
        Err((_, cause)) => checkpoint(cause),
        Ok(source) => replay_source_failure(source).into(),
    }
}

pub(in crate::derived::storage) type CheckedRow<'source, 'memory, 'resources, A, Root> =
    CanonicalStoredRoot<'source, 'memory, 'resources, A, Root, JournalError>;

type ValidationResult<Opened> = Option<Result<Opened, JournalError>>;

pub(in crate::derived::storage) type CanonicalRowOpener<
    'source,
    'call,
    'resources,
    A,
    Root,
    Opened,
> = fn(
    &'source [u8],
    EmissionMode,
    &'call ScopedMemory<'resources, A>,
    &'call dyn Fn() -> Result<(), JournalError>,
) -> Result<
    ControlFlow<(), Opened>,
    StoredRootError<<A as ResourceAdmission>::Error, <Root as SourceModel>::Error, JournalError>,
>;

type ValidationState<'result, 'source, 'call, 'resources, A, Opened, Open> = (
    &'source [u8],
    &'call ScopedMemory<'resources, A>,
    &'call dyn Fn() -> Result<(), JournalError>,
    &'result mut ValidationResult<Opened>,
    &'result mut MemoryReservation<'call, 'resources, A>,
    u64,
    Open,
);

pub(in crate::derived::storage) fn open_stored_checked<'source, 'call, 'resources, Root, A>(
    bytes: &'source [u8],
    memory: &'call ScopedMemory<'resources, A>,
    checkpoint: &'call dyn Fn() -> Result<(), JournalError>,
) -> Result<ControlFlow<(), CheckedRow<'source, 'call, 'resources, A, Root>>, JournalError>
where
    Root: SourceModel,
    Root::Error: std::error::Error + Send + Sync + 'static,
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    open_stored_checked_with::<Root, A, _, CanonicalRowOpener<'_, '_, '_, A, Root, _>>(
        bytes,
        memory,
        checkpoint,
        open_stored_root_checked::<Root, A, JournalError>,
    )
}

pub(in crate::derived::storage) fn open_stored_checked_with<
    'source,
    'call,
    'resources,
    Root,
    A,
    Opened,
    Open,
>(
    bytes: &'source [u8],
    memory: &'call ScopedMemory<'resources, A>,
    checkpoint: &'call dyn Fn() -> Result<(), JournalError>,
    opener: Open,
) -> Result<ControlFlow<(), Opened>, JournalError>
where
    Root: SourceModel,
    Root::Error: std::error::Error + Send + Sync + 'static,
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
    Open: Fn(
        &'source [u8],
        EmissionMode,
        &'call ScopedMemory<'resources, A>,
        &'call dyn Fn() -> Result<(), JournalError>,
    ) -> Result<
        ControlFlow<(), Opened>,
        StoredRootError<A::Error, Root::Error, JournalError>,
    >,
{
    if precision_wire_model::projection_checkpoint()
        .map_err(DerivedError::from)?
        .is_break()
    {
        return Ok(ControlFlow::Break(()));
    }
    let (preparation_bytes, reply) = open_reply_bytes::<Root, A, Opened>()?;
    let frame_bytes = precision_wire_model::checked_workspace_size(
        preparation_bytes,
        &[
            size_of::<ValidationState<'_, '_, '_, '_, A, Opened, Open>>(),
            size_of::<&mut ValidationState<'_, '_, '_, '_, A, Opened, Open>>(),
            size_of::<
                for<'capture, 'borrow, 'result> fn(
                    &'capture precision_wire_model::TypedFailureCapture,
                    &'borrow mut ValidationState<
                        'result,
                        'source,
                        'call,
                        'resources,
                        A,
                        Opened,
                        Open,
                    >,
                ) -> Result<(), ConsumerStop>,
            >(),
            size_of::<precision_wire_model::TypedFailureCapture>(),
            reply,
            size_of::<Result<(), ConsumerStop>>(),
            size_of::<Result<(), precision_wire_model::TypedFailureBoundaryError<ConsumerStop>>>(),
            size_of::<MemoryReservation<'_, '_, A>>(),
            size_of::<StoredRowCausePreparation<StoredModelRefusal<Root::Error>>>(),
        ],
    )
    .map_err(DerivedError::from)?;
    let frame = memory.reserve(frame_bytes);
    if precision_wire_model::projection_checkpoint()
        .map_err(DerivedError::from)?
        .is_break()
    {
        return Ok(ControlFlow::Break(()));
    }
    let mut frame = frame.map_err(Into::<DerivedError>::into)?;
    let mut result = None;
    let outcome = {
        let mut state = (
            bytes,
            memory,
            checkpoint,
            &mut result,
            &mut frame,
            preparation_bytes,
            opener,
        );
        precision_wire_model::with_typed_failure_state(
            &mut state,
            validate_stored_operation::<Root, A, Opened, Open>,
        )
    };
    match result {
        Some(Err(source)) => {
            drop(frame);
            Err(source)
        }
        result if outcome.is_ok() => {
            drop(frame);
            if precision_wire_model::projection_checkpoint()
                .map_err(DerivedError::from)?
                .is_break()
            {
                return Ok(ControlFlow::Break(()));
            }
            match result {
                Some(Ok(row)) => Ok(ControlFlow::Continue(row)),
                _ => Ok(ControlFlow::Break(())),
            }
        }
        _ => Err(DerivedError::UnreportedSourceInspection.into()),
    }
}

fn open_reply_bytes<Root, A, Opened>() -> Result<(u64, usize), DerivedError>
where
    Root: SourceModel,
    Root::Error: std::error::Error + Send + Sync + 'static,
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    let preparation_bytes = precision_wire_model::checked_workspace_size(
        0,
        &[
            size_of::<RefCell<Option<DerivedError>>>(),
            size_of::<(
                &RefCell<Option<DerivedError>>,
                &precision_wire_model::TypedFailureCapture,
            )>(),
            size_of::<
                Result<
                    ControlFlow<(), StoredRowCausePreparation<StoredModelRefusal<Root::Error>>>,
                    DerivedError,
                >,
            >(),
        ],
    )
    .map_err(DerivedError::from)?;
    // The opener owns its reply until the selected value or cause moves into
    // the already admitted destination. Selecting a cause retains the
    // original error while consulting the typed boundary.
    let open_reply = size_of::<
        Result<ControlFlow<(), Opened>, StoredRootError<A::Error, Root::Error, JournalError>>,
    >();
    let refused = size_of::<StoredRootError<A::Error, Root::Error, JournalError>>()
        + size_of::<Result<bool, precision_wire_model::ProjectionError>>();
    let reply = open_reply
        .max(refused)
        .max(size_of::<ValidationResult<Opened>>());
    Ok((preparation_bytes, reply))
}

fn validate_stored_operation<'source, 'call, 'resources, Root, A, Opened, Open>(
    capture: &precision_wire_model::TypedFailureCapture,
    (bytes, memory, checkpoint, result, frame, preparation_bytes, opener): &mut ValidationState<
        '_,
        'source,
        'call,
        'resources,
        A,
        Opened,
        Open,
    >,
) -> Result<(), ConsumerStop>
where
    Root: SourceModel,
    Root::Error: std::error::Error + Send + Sync + 'static,
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
    Open: Fn(
        &'source [u8],
        EmissionMode,
        &'call ScopedMemory<'resources, A>,
        &'call dyn Fn() -> Result<(), JournalError>,
    ) -> Result<
        ControlFlow<(), Opened>,
        StoredRootError<A::Error, Root::Error, JournalError>,
    >,
{
    let cause = match prepare_model_cause::<StoredModelRefusal<Root::Error>, A>(
        memory,
        capture,
        traverse_model_refusal::<Root>,
    ) {
        Ok(ControlFlow::Continue(cause)) => cause,
        Ok(ControlFlow::Break(())) => return Ok(()),
        Err(source) => {
            **result = Some(Err(source.into()));
            return Err(ConsumerStop);
        }
    };
    // Only the prepared cause remains live once canonical validation begins.
    let released = frame.shrink(*preparation_bytes);
    debug_assert!(released);
    let validated = opener(bytes, EmissionMode::Record, memory, *checkpoint);
    match validated {
        Ok(ControlFlow::Continue(row)) => {
            **result = Some(Ok(row));
            Ok(())
        }
        Ok(ControlFlow::Break(())) => Ok(()),
        Err(source) => {
            let failure = match capture.capture() {
                Ok(true) => match source {
                    StoredRootError::Model { source } => {
                        let classification = Root::classify_source_failure(&source);
                        let source = StoredModelRefusal { source };
                        DerivedError::InitialStoredModelInspection {
                            classification,
                            source: cause.retain(source),
                        }
                        .into()
                    }
                    source => stored_failure::<A, Root>(source),
                },
                Ok(false) => return Ok(()),
                Err(prior) => {
                    drop(source);
                    DerivedError::from(prior).into()
                }
            };
            **result = Some(Err(failure));
            Err(ConsumerStop)
        }
    }
}

pub(super) fn traverse_model_refusal<Root: SourceModel>(
    failure: &mut StoredModelRefusal<Root::Error>,
    visitor: &mut precision_wire_model::SourceDiagnosticVisitor<'_>,
) -> Result<ControlFlow<()>, precision_wire_model::SourceDiagnosticFinalizationError> {
    Root::visit_source_failure_diagnostics(&mut failure.source, visitor)
}

pub(in crate::derived::storage) fn traverse_stored_model<Root, A, Checkpoint>(
    failure: &mut StoredRootError<A::Error, Root::Error, Checkpoint>,
    visitor: &mut precision_wire_model::SourceDiagnosticVisitor<'_>,
) -> Result<ControlFlow<()>, precision_wire_model::SourceDiagnosticFinalizationError>
where
    Root: SourceModel,
    Root::Error: std::error::Error + Send + Sync + 'static,
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
    Checkpoint: std::error::Error + 'static,
{
    match failure {
        StoredRootError::Model { source } => {
            Root::visit_source_failure_diagnostics(source, visitor)
        }
        _ => Ok(ControlFlow::Continue(())),
    }
}

fn checked_source_failure_with<A, C>(
    source: SourceError<A::Error, Infallible, C>,
    checkpoint: impl FnOnce(C) -> JournalError,
) -> JournalError
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
    C: std::error::Error + 'static,
{
    match source.separate_checkpoint() {
        Err((_, cause)) => checkpoint(cause),
        Ok(SourceError::Projection { source }) => DerivedError::from(source).into(),
        Ok(source) => source_failure(source).into(),
    }
}

pub(in crate::derived::storage) fn stored_failure<A, Root>(
    source: StoredRootError<A::Error, Root::Error, JournalError>,
) -> JournalError
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
    Root: SourceModel,
    Root::Error: std::error::Error + Send + Sync + 'static,
{
    stored_failure_with::<A, Root, _>(source, std::convert::identity)
}

pub(super) fn stored_failure_with<A, Root, C>(
    source: StoredRootError<A::Error, Root::Error, C>,
    checkpoint: impl FnOnce(C) -> JournalError,
) -> JournalError
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
    Root: SourceModel,
    Root::Error: std::error::Error + Send + Sync + 'static,
    C: std::error::Error + 'static,
{
    match source {
        StoredRootError::NotCanonical => DerivedError::NonCanonical.into(),
        StoredRootError::Source { source } => {
            checked_source_failure_with::<A, _>(source, checkpoint)
        }
        StoredRootError::ReplaySource { source } => {
            checked_replay_source_failure_with::<A, _>(source, checkpoint)
        }
        StoredRootError::Model { source } => {
            let classification = Root::classify_source_failure(&source);
            let error = StoredRootError::<A::Error, Root::Error, JournalError>::Model { source };
            match classification {
                precision_wire_model::SourceFailureClass::SemanticRejection => {
                    row_failure(error).into()
                }
                precision_wire_model::SourceFailureClass::Operational
                | precision_wire_model::SourceFailureClass::Unknown => {
                    source_inspection_failure(classification, error).into()
                }
            }
        }
        StoredRootError::Emission { source } => JournalError::Emission(source),
        StoredRootError::CheckedEmission { source } => {
            checked_emission_failure_with::<A, _>(source, checkpoint)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use precision_project_format::{Expectation, GrammarError, SourceKind};
    use precision_resource_bounds::ResourceBounds;

    #[test]
    fn grammar_failure_from_replay_does_not_establish_stored_damage() {
        let grammar = GrammarError {
            offset: 3,
            expected: Expectation::Value,
            found: SourceKind::End,
        };
        let refusal =
            checked_replay_source_failure::<ResourceBounds>(SourceError::Grammar(grammar));
        let JournalError::Derived(refusal) = refusal else {
            panic!("expected replay refusal")
        };
        assert!(
            matches!(&refusal, DerivedError::SourceReplay(StoredRootError::Source {
            source: SourceError::Grammar(source),
        }) if source.offset == 3 && source.expected == Expectation::Value && source.found == SourceKind::End)
        );
        assert!(refusal.prevents_damage_attribution());
        assert!(!refusal.is_resource_refusal());
    }

    #[test]
    fn replay_preserves_the_original_checkpoint_failure() {
        let refusal = checked_replay_source_failure::<ResourceBounds>(SourceError::Checkpoint {
            offset: 3,
            source: DerivedError::NonCanonical.into(),
        });
        assert!(matches!(
            refusal,
            JournalError::Derived(DerivedError::NonCanonical)
        ));
    }
}
