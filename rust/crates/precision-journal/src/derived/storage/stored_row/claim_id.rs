use std::{
    cell::RefCell,
    ops::{ControlFlow, Range},
};

use precision_claims::{Claim, ClaimId};
#[cfg(test)]
use precision_project_format::read_exact_stored_claim_index_checked;
use precision_project_format::{
    CheckedEmissionError, EmissionMode, SourceError, StoredRootError,
    read_exact_stored_claim_index_checked_in_backend_reply, read_stored_claim_id_checked,
    read_stored_claim_index_checked,
};
use precision_resource_bounds::{MemoryReservation, ResourceAdmission, ScopedMemory};
use precision_wire_model::{
    ProjectionError, SourceModel, TypedFailureBoundaryError, TypedFailureCapture,
    checked_workspace_size, projection_checkpoint, with_typed_failure_scope,
};

use super::checked::{prepare_model_cause, stored_failure_with, traverse_model_refusal};
use super::consumer_stop::ConsumerStop;
use crate::derived::error::{StoredModelRefusal, StoredRowCausePreparation};
use crate::{DerivedError, JournalError};

type ClaimModelError = <Claim as SourceModel>::Error;
type CheckedError<A, C> = StoredRootError<A, ClaimModelError, C>;
type ClaimProjection<A, Output> = Result<ControlFlow<(), Output>, CheckedError<A, ConsumerStop>>;

pub(in crate::derived::storage) struct ClaimReadResult<Output = ClaimId> {
    reply: Option<Result<Output, JournalError>>,
    checkpoint_pending: bool,
}

impl<Output> Default for ClaimReadResult<Output> {
    fn default() -> Self {
        Self {
            reply: None,
            checkpoint_pending: false,
        }
    }
}

impl<Output> ClaimReadResult<Output> {
    fn select(&mut self, reply: Result<Output, JournalError>) {
        self.reply = Some(reply);
        self.checkpoint_pending = false;
    }

    pub(in crate::derived::storage) fn report(&mut self, error: JournalError) -> ConsumerStop {
        self.select(Err(error));
        ConsumerStop
    }

    pub(in crate::derived::storage) fn take_error(&mut self) -> JournalError {
        let pending = std::mem::take(&mut self.checkpoint_pending);
        match self.reply.take() {
            Some(Err(error)) if !pending => error,
            _ => DerivedError::UnreportedSourceInspection.into(),
        }
    }

    pub(in crate::derived::storage) fn into_error(mut self) -> JournalError {
        self.take_error()
    }
}

#[cfg(test)]
pub(super) fn read_checked_claim_id<A>(
    bytes: &[u8],
    memory: &ScopedMemory<'_, A>,
    checkpoint: &dyn Fn() -> Result<(), JournalError>,
) -> Result<ControlFlow<(), ClaimId>, JournalError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    read_checked_claim_projection(memory, checkpoint, 0, move |checkpoint| {
        read_stored_claim_id_checked(bytes, memory, checkpoint)
    })
}

/// Whether the stored identifier matches, and the span of the element it proves.
type CheckedClaimIndex = (bool, Option<Range<usize>>);

/// Opens a canonical Claim and reads its original checked index coordinates.
/// The forward reader retains the proof span even for a different identifier.
#[derive(Clone, Copy)]
pub(in crate::derived::storage) enum ClaimIndexRead {
    Forward,
    #[cfg(test)]
    Reverse {
        element: bool,
    },
}

pub(in crate::derived::storage) fn read_checked_claim_index<A>(
    bytes: &[u8],
    digest: &[u8; 32],
    memory: &ScopedMemory<'_, A>,
    checkpoint: &dyn Fn() -> Result<(), JournalError>,
    pending_reply: usize,
    read: ClaimIndexRead,
) -> Result<ControlFlow<(), CheckedClaimIndex>, JournalError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    read_checked_claim_projection(
        memory,
        checkpoint,
        pending_reply,
        move |checkpoint| match read {
            ClaimIndexRead::Forward => read_stored_claim_index_checked(
                bytes,
                EmissionMode::Record,
                memory,
                checkpoint,
                digest,
            ),
            #[cfg(test)]
            ClaimIndexRead::Reverse { element } => read_exact_stored_claim_index_checked(
                bytes,
                EmissionMode::Record,
                memory,
                checkpoint,
                digest,
                element,
            ),
        },
    )
}

fn read_checked_claim_projection<A, Output>(
    memory: &ScopedMemory<'_, A>,
    checkpoint: &dyn Fn() -> Result<(), JournalError>,
    pending_reply: usize,
    open: impl FnOnce(&dyn Fn() -> Result<(), ConsumerStop>) -> ClaimProjection<A::Error, Output>,
) -> Result<ControlFlow<(), Output>, JournalError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    if crate::derived::projection_entry()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let bytes = size_of::<RefCell<ClaimReadResult<Output>>>().saturating_sub(pending_reply);
    let admission = memory.reserve(bytes as u64);
    if crate::derived::projection_entry()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let _admission = admission.map_err(Into::<DerivedError>::into)?;
    let result = RefCell::new(ClaimReadResult::default());
    read_checked_claim_projection_in(memory, checkpoint, &result, open)
        .map_err(|ConsumerStop| result.into_inner().into_error())
}

/// Reads the exact reverse index before its point-read backend returns.
pub(in crate::derived::storage) fn read_exact_claim_index_in_backend_reply<
    A,
    const BACKEND_REPLY: u64,
>(
    bytes: &[u8],
    digest: &[u8; 32],
    frame: &MemoryReservation<'_, '_, A>,
    checkpoint: &dyn Fn() -> Result<(), JournalError>,
    pending: usize,
    element: bool,
) -> Result<ControlFlow<(), CheckedClaimIndex>, JournalError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    read_checked_claim_projection(frame.workspace(), checkpoint, pending, move |checkpoint| {
        read_exact_stored_claim_index_checked_in_backend_reply::<A, _, BACKEND_REPLY>(
            bytes,
            EmissionMode::Record,
            frame,
            checkpoint,
            digest,
            element,
        )
    })
}

/// Opens and reads the identifier while the compact checkpoint borrows its original cause.
/// The caller admits the receiving slot and consumes its selected error on a stop signal.
pub(in crate::derived::storage) fn read_checked_claim_id_in<A>(
    bytes: &[u8],
    memory: &ScopedMemory<'_, A>,
    checkpoint: &dyn Fn() -> Result<(), JournalError>,
    result: &RefCell<ClaimReadResult>,
) -> Result<ControlFlow<(), ClaimId>, ConsumerStop>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    read_checked_claim_projection_in(memory, checkpoint, result, move |checkpoint| {
        read_stored_claim_id_checked(bytes, memory, checkpoint)
    })
}

fn read_checked_claim_projection_in<A, Output>(
    memory: &ScopedMemory<'_, A>,
    checkpoint: &dyn Fn() -> Result<(), JournalError>,
    result: &RefCell<ClaimReadResult<Output>>,
    open: impl FnOnce(&dyn Fn() -> Result<(), ConsumerStop>) -> ClaimProjection<A::Error, Output>,
) -> Result<ControlFlow<(), Output>, ConsumerStop>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    let report = |source: JournalError| result.borrow_mut().report(source);
    let projection_failure = |source| report(DerivedError::from(source).into());
    if crate::derived::projection_entry()
        .map_err(report)?
        .is_break()
    {
        return Ok(ControlFlow::Break(()));
    }
    let (total, retired, trace_validation) =
        claim_opening_bytes::<A, Output>(size_of_val(&open)).map_err(projection_failure)?;
    let frame = memory.reserve(total);
    if crate::derived::projection_entry()
        .map_err(report)?
        .is_break()
    {
        return Ok(ControlFlow::Break(()));
    }
    let mut frame = frame.map_err(|source| report(Into::<DerivedError>::into(source).into()))?;
    let outcome = with_typed_failure_scope(|capture| {
        let cause = match prepare_model_cause::<StoredModelRefusal<ClaimModelError>, A>(
            memory,
            capture,
            traverse_model_refusal::<Claim>,
        ) {
            Ok(ControlFlow::Continue(cause)) => cause,
            Ok(ControlFlow::Break(())) => return Ok(()),
            Err(source) => {
                return Err(report(source.into()));
            }
        };
        let released = frame.shrink(retired);
        debug_assert!(released);
        let callback_frame = RefCell::new(&mut frame);
        let signal = || checkpoint_signal(&callback_frame, checkpoint, result);
        let opened = if trace_validation {
            let started = std::time::Instant::now();
            let opened = open(&signal);
            tracing::trace!(elapsed = ?started.elapsed(), "claim canonical validation completed");
            opened
        } else {
            open(&signal)
        };
        finish_read::<A, Output>(capture, result, opened, cause)
    });
    let flow = {
        let mut read = result.borrow_mut();
        if outcome.is_err() || !read.checkpoint_pending && matches!(read.reply, Some(Err(_))) {
            return Err(ConsumerStop);
        }
        let completed = if read.checkpoint_pending {
            None
        } else {
            read.reply.take().and_then(Result::ok)
        };
        match completed {
            Some(value) => ControlFlow::Continue(value),
            None => ControlFlow::Break(()),
        }
    };
    drop(frame);
    if crate::derived::projection_entry()
        .map_err(report)?
        .is_break()
    {
        return Ok(ControlFlow::Break(()));
    }
    Ok(flow)
}

fn claim_opening_bytes<A: ResourceAdmission + ?Sized, Output>(
    opener_bytes: usize,
) -> Result<(u64, u64, bool), precision_wire_model::ProjectionError> {
    type Preparation = StoredRowCausePreparation<StoredModelRefusal<ClaimModelError>>;
    let preparation_bytes = checked_workspace_size(
        0,
        &[
            size_of::<RefCell<Option<DerivedError>>>(),
            size_of::<(&RefCell<Option<DerivedError>>, &TypedFailureCapture)>(),
            size_of::<Result<ControlFlow<(), Preparation>, DerivedError>>(),
        ],
    )?;
    let trace_validation = tracing::enabled!(tracing::Level::TRACE);
    let timing = if trace_validation {
        size_of::<std::time::Instant>()
    } else {
        0
    };
    let opening_bytes = checked_workspace_size(
        0,
        &[
            size_of::<ClaimProjection<A::Error, Output>>(),
            size_of::<Preparation>(),
            timing,
            size_of::<RefCell<&mut MemoryReservation<'_, '_, A>>>(),
            size_of::<(
                &RefCell<&mut MemoryReservation<'_, '_, A>>,
                &dyn Fn() -> Result<(), JournalError>,
                &RefCell<ClaimReadResult<Output>>,
            )>(),
        ],
    )?;
    // The prepared cause replaces the empty return from its allocator.
    // Only the larger of that preparation and the actual projection is live.
    let phase = preparation_bytes.max(opening_bytes);
    let total = checked_workspace_size(
        phase,
        &[
            size_of::<TypedFailureCapture>(),
            size_of::<Result<(), ConsumerStop>>(),
            size_of::<Result<(), TypedFailureBoundaryError<ConsumerStop>>>(),
            opener_bytes,
            size_of::<&dyn Fn() -> Result<(), JournalError>>(),
            size_of::<bool>(),
            size_of::<MemoryReservation<'_, '_, A>>(),
        ],
    )?;
    Ok((total, phase - opening_bytes, trace_validation))
}

fn checkpoint_signal<A, Output>(
    frame: &RefCell<&mut MemoryReservation<'_, '_, A>>,
    checkpoint: &dyn Fn() -> Result<(), JournalError>,
    result: &RefCell<ClaimReadResult<Output>>,
) -> Result<(), ConsumerStop>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    let receiving = {
        let read = result.borrow();
        if read.checkpoint_pending {
            return Err(ConsumerStop);
        }
        if read.reply.is_none() {
            size_of_val(&read.reply)
        } else {
            0
        }
    };
    // The selected failure moves into the same slot used for the completed projection.
    let select = |source| {
        let mut result = result.borrow_mut();
        result.reply = Some(Err(source));
        result.checkpoint_pending = true;
        ConsumerStop
    };
    // The original callback error moves into the admitted receiving slot.
    // The final Format reply remains empty until the source traversal finishes.
    let callback = size_of::<Result<(), JournalError>>().saturating_sub(receiving);
    let checkpoint_reply = size_of::<Result<ControlFlow<()>, ProjectionError>>();
    let bookkeeping = size_of::<&RefCell<ClaimReadResult<Output>>>() + size_of::<(u64, bool)>();
    let available = size_of::<ClaimProjection<A::Error, Output>>();
    let admission = size_of::<Result<(), A::Error>>() + checkpoint_reply;
    let extra = (callback.max(admission) + bookkeeping).saturating_sub(available) as u64;
    // The original live-memory admission also checks execution when no
    // extra bytes are needed. Keep it before the caller's checkpoint.
    let grant = frame.borrow_mut().grow(extra);
    let admitted = grant.is_ok();
    let outcome = (|| {
        if projection_checkpoint()
            .map_err(|source| select(DerivedError::from(source).into()))?
            .is_break()
        {
            return Ok(());
        }
        grant.map_err(|failure| select(Into::<DerivedError>::into(failure).into()))?;
        checkpoint().map_err(select)
    })();
    if admitted && extra != 0 {
        let released = frame.borrow_mut().shrink(extra);
        debug_assert!(released);
    }
    outcome
}

fn finish_read<A, Output>(
    capture: &TypedFailureCapture,
    result: &RefCell<ClaimReadResult<Output>>,
    read: ClaimProjection<A::Error, Output>,
    cause: StoredRowCausePreparation<StoredModelRefusal<ClaimModelError>>,
) -> Result<(), ConsumerStop>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    match read {
        Ok(ControlFlow::Continue(value)) => {
            result.borrow_mut().select(Ok(value));
            Ok(())
        }
        Ok(ControlFlow::Break(())) => Ok(()),
        Err(source) => {
            let selected = match capture.capture() {
                Ok(true) => {
                    if matches!(
                        &source,
                        StoredRootError::Source {
                            source: SourceError::Checkpoint { .. }
                        } | StoredRootError::ReplaySource {
                            source: SourceError::Checkpoint { .. }
                        } | StoredRootError::CheckedEmission {
                            source: CheckedEmissionError::Checkpoint(_)
                        }
                    ) && result.borrow().checkpoint_pending
                    {
                        result.borrow_mut().checkpoint_pending = false;
                        return Err(ConsumerStop);
                    }
                    match source {
                        StoredRootError::Model { source } => {
                            let classification = Claim::classify_source_failure(&source);
                            DerivedError::InitialStoredModelInspection {
                                classification,
                                source: cause.retain(StoredModelRefusal { source }),
                            }
                            .into()
                        }
                        source => stored_failure_with::<A, Claim, _>(source, |_| {
                            DerivedError::UnreportedSourceInspection.into()
                        }),
                    }
                }
                Ok(false) => return Ok(()),
                Err(source) => DerivedError::from(source).into(),
            };
            result.borrow_mut().select(Err(selected));
            Err(ConsumerStop)
        }
    }
}

pub(in crate::derived::storage) fn parse_stored_claim_id(bytes: &[u8]) -> Option<ClaimId> {
    let text = bytes.strip_prefix(b"\"")?.strip_suffix(b"\"")?;
    std::str::from_utf8(text).ok()?.parse().ok()
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use precision_resource_bounds::ResourceBounds;

    use super::*;

    #[test]
    fn compact_checkpoint_checks_live_execution_with_a_vacant_reply() {
        use precision_resource_bounds::{
            DiagnosticContinuation, DiagnosticReservations, ResourceBound, ResourceBoundError,
        };

        struct ExecutionAdmission {
            bounds: ResourceBounds,
            zero_requests: Cell<usize>,
        }

        impl ResourceAdmission for ExecutionAdmission {
            type Error = ResourceBoundError;
            type Registration = ();

            fn resource_refusal(&self, cause: Self::Error) -> Self::Error {
                cause
            }

            fn check(&self, bound: ResourceBound, attempted: u64) -> Result<(), Self::Error> {
                self.bounds.check(bound, attempted)
            }

            fn checked_total(
                &self,
                bound: ResourceBound,
                current: u64,
                additional: u64,
            ) -> Result<u64, Self::Error> {
                self.bounds.checked_total(bound, current, additional)
            }

            fn admit_live_memory(
                &self,
                current: u64,
                additional: u64,
                registration: &mut (),
            ) -> Result<(), Self::Error> {
                if additional == 0 {
                    self.zero_requests.set(self.zero_requests.get() + 1);
                    return Err(ResourceBoundError::LimitReached {
                        bound: ResourceBound::PassTimeBudget,
                        limit: 0,
                        attempted: 1,
                    });
                }
                self.bounds
                    .admit_live_memory(current, additional, registration)
            }

            fn admit_source_scratch(
                &self,
                current: u64,
                additional: u64,
                registration: &mut (),
            ) -> Result<(), Self::Error> {
                self.bounds
                    .admit_source_scratch(current, additional, registration)
            }

            fn prepare_diagnostic_retention(
                &self,
                reservations: DiagnosticReservations<'_, '_>,
                resume: &mut DiagnosticContinuation<'_>,
            ) -> Result<(), Self::Error> {
                self.bounds
                    .prepare_diagnostic_retention(reservations, resume)
            }
        }

        type Completion = [u8; 128];
        let admission = ExecutionAdmission {
            bounds: ResourceBounds::default(),
            zero_requests: Cell::new(0),
        };
        let memory = ScopedMemory::new(&admission);
        let _reply = memory
            .reserve(size_of::<RefCell<ClaimReadResult<Completion>>>() as u64)
            .unwrap();
        let mut projection = memory
            .reserve(size_of::<ClaimProjection<ResourceBoundError, Completion>>() as u64)
            .unwrap();
        let frame = RefCell::new(&mut projection);
        let result = RefCell::new(ClaimReadResult::<Completion>::default());
        let checkpoint =
            || panic!("the original checkpoint runs only after checked live execution");
        assert!(matches!(
            checkpoint_signal(&frame, &checkpoint, &result),
            Err(ConsumerStop)
        ));
        assert_eq!(admission.zero_requests.get(), 1);
        let stopping = result.into_inner();
        assert!(stopping.checkpoint_pending);
        assert!(matches!(
            stopping.reply,
            Some(Err(JournalError::Derived(DerivedError::Bound(
                ResourceBoundError::LimitReached {
                    bound: ResourceBound::PassTimeBudget,
                    limit: 0,
                    attempted: 1,
                }
            ))))
        ));
    }

    #[test]
    fn original_checkpoint_cause_survives_compact_checked_claim_opening() {
        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let sibling = memory.reserve(32).unwrap();
        let calls = Cell::new(0);
        let original = || {
            let next = calls.get() + 1;
            calls.set(next);
            if next == 2 {
                Err(DerivedError::UnreportedEmissionStop.into())
            } else {
                Ok(())
            }
        };
        let error = read_checked_claim_id(b"{}", &memory, &original).unwrap_err();
        assert!(matches!(
            error,
            JournalError::Derived(DerivedError::UnreportedEmissionStop)
        ));
        assert_eq!(calls.get(), 2);
        assert_eq!(memory.retained_bytes(), 32);
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
    }

    #[test]
    fn an_earlier_typed_stop_keeps_the_compact_checkpoint_tentative() {
        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let calls = Cell::new(0);
        let outcome = with_typed_failure_scope(|earlier| {
            let checkpoint = || {
                let next = calls.get() + 1;
                calls.set(next);
                if next == 2 {
                    assert_eq!(earlier.capture(), Ok(true));
                    Err(DerivedError::UnreportedEmissionStop.into())
                } else {
                    Ok(())
                }
            };
            assert!(
                read_checked_claim_id(b"{}", &memory, &checkpoint)
                    .unwrap()
                    .is_break()
            );
            Err::<(), _>(std::io::Error::from(std::io::ErrorKind::Interrupted))
        });
        assert!(
            matches!(outcome, Err(TypedFailureBoundaryError::Operation(source))
            if source.kind() == std::io::ErrorKind::Interrupted)
        );
        assert_eq!(calls.get(), 2);
        assert_eq!(memory.retained_bytes(), 0);
    }
}
