use std::{
    cell::RefCell,
    convert::Infallible,
    ops::{ControlFlow, Range},
};

use precision_claims::{Claim, ClaimId, ClaimSourceFactsError, Element};
use precision_project_format::{
    CheckedEmissionError, CompareSink, EmissionError, EmissionMode, SourceError, StoredRootError,
    emit_scoped_checked, open_stored_claim_checked, open_stored_claim_with_keys_checked,
    read_stored_claim_element_span_checked,
};
use precision_resource_bounds::ResourceAdmission;
use precision_resource_bounds::{MemoryReservation, ScopedMemory};
use precision_wire_model::{Projection, SourceContext, SourceModel, SourceNode, WireValue};

use crate::derived::storage::emission::checked_emission_failure;
#[cfg(test)]
use crate::derived::storage::stored_row::open_stored_checked;
use crate::derived::storage::stored_row::{
    CanonicalRowOpener, CheckedRow, ClaimIndexRead, checked_replay_source_failure,
    open_stored_checked_with, prepare_model_cause, read_checked_claim_index, row_failure,
};
use crate::{DerivedError, JournalError};

mod validated;
pub(super) use validated::{
    ClaimIndexElement, ValidatedClaimId, matches_submitted_element, open_validated_claim,
    read_validated_claim_id,
};

/// Borrows the submitted claim with this digest from the verified order.
pub(super) fn find_candidate_claim<'claims>(
    candidates: &'claims [Claim],
    digest: &[u8; 32],
) -> Option<&'claims Claim> {
    let index = candidates
        .binary_search_by(|claim| claim.id().digest().cmp(digest))
        .ok()?;
    candidates.get(index)
}

/// Reads canonical claim facts under the caller's original checkpoint and account.
///
/// # Errors
/// Original checkpoint, source, semantic, identity, canonicality or admission refusal.
pub(super) fn read_claim_checked<'memory, 'resources, A>(
    bytes: &[u8],
    memory: &'memory ScopedMemory<'resources, A>,
    mut checkpoint: &dyn Fn() -> Result<(), JournalError>,
) -> Result<ControlFlow<(), ReservedClaimFacts<'memory, 'resources, A>>, JournalError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    type KeyedRow<'source, 'memory, 'resources, A> = (
        CheckedRow<'source, 'memory, 'resources, A, Claim>,
        Option<Keys>,
    );

    if crate::derived::checked_checkpoint(&mut checkpoint)?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    // The original open returns the row and observed keys into one reply.
    // Only the selected row remains when the caller reserves and reads facts.
    let opened = size_of::<Result<ControlFlow<(), KeyedRow<'_, '_, '_, A>>, JournalError>>();
    let reserve_facts =
        size_of::<Result<ControlFlow<(), MemoryReservation<'_, '_, A>>, JournalError>>();
    let read_keys = size_of::<Result<ControlFlow<(), Keys>, JournalError>>();
    let selected = size_of::<KeyedRow<'_, '_, '_, A>>() + reserve_facts.max(read_keys);
    let bytes_needed = precision_wire_model::checked_workspace_size(
        0,
        &[
            opened.max(selected),
            size_of::<MemoryReservation<'_, '_, A>>(),
        ],
    )
    .map_err(DerivedError::from)?;
    let handoff = memory.reserve(bytes_needed);
    if crate::derived::projection_entry()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let handoff = handoff.map_err(Into::<DerivedError>::into)?;
    let ControlFlow::Continue((row, observed_keys)) = open_claim_after_checkpoint_with(
        bytes,
        memory,
        checkpoint,
        open_stored_claim_with_keys_checked::<A, JournalError>
            as CanonicalRowOpener<'_, '_, '_, A, Claim, _>,
    )?
    else {
        return Ok(ControlFlow::Break(()));
    };
    let ControlFlow::Continue(reservation) = reserve_claim_facts(memory)? else {
        return Ok(ControlFlow::Break(()));
    };
    let keys = match observed_keys {
        Some(keys) => {
            if crate::derived::checked_checkpoint(&mut checkpoint)?.is_break() {
                return Ok(ControlFlow::Break(()));
            }
            ControlFlow::Continue(keys)
        }
        None => read_verified_keys(&row)?,
    };
    let facts = keys.map_continue(|(id, element)| ReservedClaimFacts {
        id,
        element,
        _reservation: reservation,
    });
    drop(handoff);
    if crate::derived::projection_entry()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    Ok(facts)
}

fn open_checked_claim<'source, 'memory, 'resources, A>(
    bytes: &'source [u8],
    memory: &'memory ScopedMemory<'resources, A>,
    mut checkpoint: &'memory dyn Fn() -> Result<(), JournalError>,
) -> Result<ControlFlow<(), CheckedRow<'source, 'memory, 'resources, A, Claim>>, JournalError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    if crate::derived::checked_checkpoint(&mut checkpoint)?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    open_claim_after_checkpoint(bytes, memory, checkpoint)
}

fn open_claim_after_checkpoint<'source, 'memory, 'resources, A>(
    bytes: &'source [u8],
    memory: &'memory ScopedMemory<'resources, A>,
    checkpoint: &'memory dyn Fn() -> Result<(), JournalError>,
) -> Result<ControlFlow<(), CheckedRow<'source, 'memory, 'resources, A, Claim>>, JournalError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    open_claim_after_checkpoint_with(
        bytes,
        memory,
        checkpoint,
        open_stored_claim_checked::<A, JournalError> as CanonicalRowOpener<'_, '_, '_, A, Claim, _>,
    )
}

fn open_claim_after_checkpoint_with<'source, 'memory, 'resources, A, Opened>(
    bytes: &'source [u8],
    memory: &'memory ScopedMemory<'resources, A>,
    checkpoint: &'memory dyn Fn() -> Result<(), JournalError>,
    opener: impl Fn(
        &'source [u8],
        EmissionMode,
        &'memory ScopedMemory<'resources, A>,
        &'memory dyn Fn() -> Result<(), JournalError>,
    ) -> Result<
        ControlFlow<(), Opened>,
        StoredRootError<A::Error, <Claim as SourceModel>::Error, JournalError>,
    >,
) -> Result<ControlFlow<(), Opened>, JournalError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    if crate::derived::projection_entry()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let timing_frame = memory.reserve(
        (size_of::<Option<std::time::Instant>>() + size_of::<MemoryReservation<'_, '_, A>>())
            as u64,
    );
    if precision_wire_model::projection_checkpoint()
        .map_err(DerivedError::from)?
        .is_break()
    {
        return Ok(ControlFlow::Break(()));
    }
    let timing_frame = timing_frame.map_err(Into::<DerivedError>::into)?;
    let validation_started = tracing::enabled!(tracing::Level::TRACE).then(std::time::Instant::now);
    let verified =
        open_stored_checked_with::<Claim, A, Opened, _>(bytes, memory, checkpoint, opener);
    if precision_wire_model::projection_checkpoint()
        .map_err(DerivedError::from)?
        .is_break()
    {
        return Ok(ControlFlow::Break(()));
    }
    if let Some(started) = validation_started {
        tracing::trace!(elapsed = ?started.elapsed(), "claim canonical validation completed");
    }
    drop(timing_frame);
    verified
}

/// Reads an item Claim, using an exact canonical comparison when its submitted model is available.
///
/// A missing candidate or a difference in the stored bytes retains the original source validation.
pub(super) fn read_item_claim_checked<'memory, 'resources, A>(
    bytes: &[u8],
    digest: &[u8; 32],
    candidates: &[Claim],
    memory: &'memory ScopedMemory<'resources, A>,
    checkpoint: &dyn Fn() -> Result<(), JournalError>,
) -> Result<ControlFlow<(), ReservedClaimFacts<'memory, 'resources, A>>, JournalError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    if let Some(candidate) = find_candidate_claim(candidates, digest) {
        match matches_candidate_claim(bytes, candidate, memory, checkpoint)? {
            ControlFlow::Continue(true) => {
                let ControlFlow::Continue(reservation) = reserve_claim_facts(memory)? else {
                    return Ok(ControlFlow::Break(()));
                };
                return Ok(ControlFlow::Continue(ReservedClaimFacts {
                    id: candidate.id(),
                    element: candidate.content().element(),
                    _reservation: reservation,
                }));
            }
            ControlFlow::Continue(false) => {}
            ControlFlow::Break(()) => return Ok(ControlFlow::Break(())),
        }
    }
    read_claim_checked(bytes, memory, checkpoint)
}

fn matches_candidate_claim<A>(
    bytes: &[u8],
    candidate: &Claim,
    memory: &ScopedMemory<'_, A>,
    mut checkpoint: &dyn Fn() -> Result<(), JournalError>,
) -> Result<ControlFlow<(), bool>, JournalError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    if crate::derived::checked_checkpoint(&mut checkpoint)?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    match_candidate_after_checkpoint(bytes, candidate, memory, checkpoint)
}

/// Reads the original checked ID and exact index element for a stable item view.
pub(super) fn read_claim_index_checked<A>(
    bytes: &[u8],
    digest: &[u8; 32],
    candidates: &[Claim],
    memory: &ScopedMemory<'_, A>,
    mut checkpoint: &dyn Fn() -> Result<(), JournalError>,
    pending_reply: usize,
) -> Result<ControlFlow<(), (bool, Option<ClaimIndexElement>)>, JournalError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    if crate::derived::checked_checkpoint(&mut checkpoint)?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    if let Some(candidate) = find_candidate_claim(candidates, digest) {
        match match_candidate_after_checkpoint(bytes, candidate, memory, checkpoint)? {
            ControlFlow::Continue(true) => {
                return Ok(ControlFlow::Continue((
                    true,
                    Some(ClaimIndexElement::Typed(candidate.content().element())),
                )));
            }
            ControlFlow::Continue(false) => {
                if crate::derived::checked_checkpoint(&mut checkpoint)?.is_break() {
                    return Ok(ControlFlow::Break(()));
                }
            }
            ControlFlow::Break(()) => return Ok(ControlFlow::Break(())),
        }
    }
    read_checked_claim_index(
        bytes,
        digest,
        memory,
        checkpoint,
        pending_reply,
        ClaimIndexRead::Forward,
    )
    .map(|flow| flow.map_continue(|(matches, span)| (matches, span.map(ClaimIndexElement::Stored))))
}

pub(super) fn match_candidate_after_checkpoint<A, T: WireValue + ?Sized>(
    bytes: &[u8],
    candidate: &T,
    memory: &ScopedMemory<'_, A>,
    mut checkpoint: &dyn Fn() -> Result<(), JournalError>,
) -> Result<ControlFlow<(), bool>, JournalError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    if crate::derived::projection_entry()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let bytes_needed = precision_wire_model::checked_workspace_size(
        0,
        &[
            size_of::<CompareSink<'_>>(),
            size_of::<MemoryReservation<'_, '_, A>>(),
            size_of::<Result<ControlFlow<()>, CheckedEmissionError<A::Error, JournalError>>>(),
            size_of::<Result<(), EmissionError>>(),
            size_of::<Result<ControlFlow<(), bool>, JournalError>>(),
            size_of::<(
                &[u8],
                &T,
                &ScopedMemory<'_, A>,
                &dyn Fn() -> Result<(), JournalError>,
            )>(),
        ],
    )
    .map_err(DerivedError::from)?;
    let frame = memory.reserve(bytes_needed);
    if crate::derived::projection_entry()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let _frame = frame.map_err(Into::<DerivedError>::into)?;
    let mut sink = CompareSink::new(bytes);
    let compared = match emit_scoped_checked(
        candidate,
        EmissionMode::Record,
        &mut sink,
        memory,
        &mut checkpoint,
    ) {
        Ok(ControlFlow::Continue(())) => sink.finish(),
        Ok(ControlFlow::Break(())) => return Ok(ControlFlow::Break(())),
        Err(CheckedEmissionError::Emission(EmissionError::Mismatch)) => {
            Err(EmissionError::Mismatch)
        }
        Err(source) => return Err(checked_emission_failure::<A>(source)),
    };
    match compared {
        Ok(()) => Ok(ControlFlow::Continue(true)),
        Err(EmissionError::Mismatch) => Ok(ControlFlow::Continue(false)),
        Err(source) => Err(JournalError::Emission(source)),
    }
}

fn reserve_claim_facts<'memory, 'resources, A>(
    memory: &'memory ScopedMemory<'resources, A>,
) -> Result<ControlFlow<(), MemoryReservation<'memory, 'resources, A>>, JournalError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    if crate::derived::projection_entry()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let reservation = memory.reserve(size_of::<ReservedClaimFacts<'_, '_, A>>() as u64);
    if crate::derived::projection_entry()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    Ok(ControlFlow::Continue(
        reservation.map_err(Into::<DerivedError>::into)?,
    ))
}

type Keys = (ClaimId, Element);
type KeysError = ClaimSourceFactsError<Infallible>;
type KeysVisitor<'call> = dyn FnMut(&SourceContext<'_>, SourceNode<'_>) -> ControlFlow<()> + 'call;

/// Locates the canonical Element after validation and key matching in the same stable store view.
pub(super) fn read_claim_element_span<A>(
    bytes: &[u8],
    memory: &ScopedMemory<'_, A>,
    checkpoint: &dyn Fn() -> Result<(), JournalError>,
) -> Result<ControlFlow<(), Option<Range<usize>>>, JournalError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    if crate::derived::projection_entry()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let bytes_needed = precision_wire_model::checked_workspace_size(
        0,
        &[
            size_of::<MemoryReservation<'_, '_, A>>(),
            size_of::<
                Result<
                    ControlFlow<(), Option<Range<usize>>>,
                    SourceError<A::Error, Infallible, JournalError>,
                >,
            >(),
            size_of::<(
                &[u8],
                &ScopedMemory<'_, A>,
                &dyn Fn() -> Result<(), JournalError>,
            )>(),
        ],
    )
    .map_err(DerivedError::from)?;
    let frame = memory.reserve(bytes_needed);
    if crate::derived::projection_entry()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let _frame = frame.map_err(Into::<DerivedError>::into)?;
    read_stored_claim_element_span_checked(bytes, memory, checkpoint)
        .map_err(checked_replay_source_failure::<A>)
}

fn read_verified_keys<A, Root: SourceModel>(
    row: &CheckedRow<'_, '_, '_, A, Root>,
) -> Result<ControlFlow<(), Keys>, JournalError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    project_keys(
        row.memory(),
        size_of::<CheckedRow<'_, '_, '_, A, Root>>() as u64,
        |visit| row.project_source(visit),
    )
}

fn project_keys<A>(
    memory: &ScopedMemory<'_, A>,
    row_bytes: u64,
    project: impl FnOnce(
        &mut KeysVisitor<'_>,
    ) -> Result<Projection, SourceError<A::Error, Infallible, JournalError>>,
) -> Result<ControlFlow<(), Keys>, JournalError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    use precision_wire_model::TypedFailureBoundaryError;

    if precision_wire_model::projection_checkpoint()
        .map_err(DerivedError::from)?
        .is_break()
    {
        return Ok(ControlFlow::Break(()));
    }
    let bytes = projected_key_bytes::<A>(row_bytes, size_of_val(&project))?;
    let frame = memory.reserve(bytes);
    if precision_wire_model::projection_checkpoint()
        .map_err(DerivedError::from)?
        .is_break()
    {
        return Ok(ControlFlow::Break(()));
    }
    let frame = frame.map_err(Into::<DerivedError>::into)?;
    let outcome = precision_wire_model::with_typed_failure_scope(|capture| {
        let ControlFlow::Continue(cause) =
            prepare_model_cause::<KeysError, A>(memory, capture, |source, visitor| {
                source.visit_diagnostics(|never, _| match *never {}, visitor)
            })?
        else {
            return Ok(ControlFlow::Break(()));
        };
        let mut cause = Some(cause);
        let failure = RefCell::new(None);
        let mut keys = None;
        let projected = project(&mut |context, source| match Claim::read_source_keys(
            context, source,
        ) {
            Ok(ControlFlow::Continue(value)) => {
                keys = Some(value);
                ControlFlow::Continue(())
            }
            Ok(ControlFlow::Break(())) => ControlFlow::Break(()),
            Err(source) => {
                capture.retain_failure(
                    &failure,
                    || {
                        let Some(cause) = cause.take() else {
                            return DerivedError::UnreportedSourceInspection.into();
                        };
                        let classification = source.classify();
                        let source = cause.retain(source);
                        DerivedError::RetainedSourceInspection {
                            classification,
                            source,
                        }
                        .into()
                    },
                    |source| DerivedError::from(source).into(),
                );
                ControlFlow::Break(())
            }
        });
        if let Some(source) = failure.into_inner() {
            return Err(source);
        }
        match projected {
            Ok(Projection::Completed) => keys
                .map(ControlFlow::Continue)
                .ok_or_else(|| row_failure(ClaimFactsProjectionError::MissingRoot).into()),
            Ok(Projection::Stopped) => Ok(ControlFlow::Break(())),
            Err(source) => match capture.capture() {
                Ok(true) => Err(checked_replay_source_failure::<A>(source)),
                Ok(false) => Ok(ControlFlow::Break(())),
                Err(prior) => Err(DerivedError::from(prior).into()),
            },
        }
    })
    .map_err(|error| match error {
        TypedFailureBoundaryError::Operation(source) => source,
        TypedFailureBoundaryError::Unreported => {
            checked_replay_source_failure::<A>(SourceError::UnreportedTypedFailure)
        }
    });
    drop(frame);
    match outcome {
        Ok(flow) => {
            match precision_wire_model::projection_checkpoint().map_err(DerivedError::from)? {
                ControlFlow::Continue(()) => Ok(flow),
                ControlFlow::Break(()) => Ok(ControlFlow::Break(())),
            }
        }
        Err(source) => Err(source),
    }
}

fn projected_key_bytes<A: ResourceAdmission + ?Sized>(
    row_bytes: u64,
    project_bytes: usize,
) -> Result<u64, DerivedError> {
    use precision_wire_model::{TypedFailureBoundaryError, TypedFailureCapture};
    precision_wire_model::checked_workspace_size(
        row_bytes,
        &[
            project_bytes,
            size_of::<MemoryReservation<'_, '_, A>>(),
            size_of::<TypedFailureCapture>(),
            size_of::<Option<Keys>>(),
            size_of::<RefCell<Option<JournalError>>>(),
            size_of::<Option<crate::derived::error::StoredRowCausePreparation<KeysError>>>(),
            size_of::<(
                &mut Option<Keys>,
                &RefCell<Option<JournalError>>,
                &mut Option<crate::derived::error::StoredRowCausePreparation<KeysError>>,
                &TypedFailureCapture,
            )>(),
            size_of::<&SourceContext<'_>>(),
            size_of::<SourceNode<'_>>(),
            size_of::<Result<ControlFlow<(), Keys>, KeysError>>(),
            size_of::<Result<ControlFlow<(), Keys>, JournalError>>(),
            size_of::<Result<ControlFlow<(), Keys>, TypedFailureBoundaryError<JournalError>>>(),
            size_of::<Result<Projection, SourceError<A::Error, Infallible, JournalError>>>(),
        ],
    )
    .map_err(DerivedError::from)
}

/// Fixed claim facts and their completed-result admission.
#[derive(Debug)]
pub(super) struct ReservedClaimFacts<'memory, 'resources, A: ResourceAdmission + ?Sized> {
    id: ClaimId,
    element: Element,
    _reservation: MemoryReservation<'memory, 'resources, A>,
}

impl<A: ResourceAdmission + ?Sized> ReservedClaimFacts<'_, '_, A> {
    pub(super) const fn id(&self) -> ClaimId {
        self.id
    }
    pub(super) const fn element(&self) -> Element {
        self.element
    }
}

#[derive(Debug, thiserror::Error)]
enum ClaimFactsProjectionError {
    #[error("typed claim source delivered no fixed facts")]
    MissingRoot,
}

#[cfg(test)]
mod tests;
