use std::{
    cell::RefCell,
    convert::Infallible,
    ops::{ControlFlow, Range},
};

use precision_claims::{Claim, ClaimId, ClaimIdParseError, Element};
use precision_project_format::{
    CompareSink, EmissionError, EmissionMode, SourceError, emit_scoped,
};
use precision_resource_bounds::{MemoryReservation, ResourceAdmission, ScopedMemory};

use super::{
    CheckedRow, checked_replay_source_failure, find_candidate_claim,
    match_candidate_after_checkpoint, open_checked_claim, open_claim_after_checkpoint,
};
use crate::derived::storage::stored_row::{
    ClaimReadResult, ConsumerStop, read_checked_claim_id_in,
};
use crate::{DerivedError, JournalError};

enum ClaimRecord<'source, 'memory, 'resources, A: ResourceAdmission + ?Sized> {
    Submitted(&'source Claim),
    Stored(CheckedRow<'source, 'memory, 'resources, A, Claim>),
}

/// Element evidence usable after releasing the original item guard.
pub(in crate::derived::storage::editions) enum ClaimIndexElement {
    Typed(Element),
    /// Resolvable only on the same stable store view.
    Stored(Range<usize>),
}

/// Complete Claim evidence held within the original borrowed record.
pub(in crate::derived::storage::editions) struct ValidatedClaim<
    'source,
    'memory,
    'resources,
    A: ResourceAdmission + ?Sized,
> {
    record: ClaimRecord<'source, 'memory, 'resources, A>,
    memory: &'memory ScopedMemory<'resources, A>,
    _reservation: MemoryReservation<'memory, 'resources, A>,
}

pub(in crate::derived::storage::editions) fn open_validated_claim<'source, 'memory, 'resources, A>(
    bytes: &'source [u8],
    candidates: Option<(&[u8; 32], &'source [Claim])>,
    memory: &'memory ScopedMemory<'resources, A>,
    mut checkpoint: &'memory dyn Fn() -> Result<(), JournalError>,
) -> Result<ControlFlow<(), ValidatedClaim<'source, 'memory, 'resources, A>>, JournalError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    if crate::derived::checked_checkpoint(&mut checkpoint)?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let bytes_needed = precision_wire_model::checked_workspace_size(
        0,
        &[
            size_of::<([u8; 32], &[Claim])>(),
            size_of::<Result<ControlFlow<(), bool>, JournalError>>(),
            size_of::<Result<ControlFlow<(), CheckedRow<'_, '_, '_, A, Claim>>, JournalError>>(),
            size_of::<MemoryReservation<'_, '_, A>>(),
        ],
    )
    .map_err(DerivedError::from)?;
    let frame = memory.reserve(bytes_needed);
    if crate::derived::projection_entry()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let frame = frame.map_err(Into::<DerivedError>::into)?;
    let reservation = memory.reserve(size_of::<ValidatedClaim<'_, '_, '_, A>>() as u64);
    if crate::derived::projection_entry()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let reservation = reservation.map_err(Into::<DerivedError>::into)?;
    let candidate = candidates.and_then(|(digest, claims)| find_candidate_claim(claims, digest));
    if let Some(claim) = candidate {
        match match_candidate_after_checkpoint(bytes, claim, memory, checkpoint)? {
            ControlFlow::Continue(true) => {
                return Ok(ControlFlow::Continue(ValidatedClaim {
                    record: ClaimRecord::Submitted(claim),
                    memory,
                    _reservation: reservation,
                }));
            }
            ControlFlow::Continue(false) => {}
            ControlFlow::Break(()) => return Ok(ControlFlow::Break(())),
        }
    }
    drop(frame);
    let opened = if candidate.is_some() {
        open_checked_claim(bytes, memory, checkpoint)
    } else {
        open_claim_after_checkpoint(bytes, memory, checkpoint)
    }?;
    Ok(opened.map_continue(|row| ValidatedClaim {
        record: ClaimRecord::Stored(row),
        memory,
        _reservation: reservation,
    }))
}

/// The identity checked for one exact item key and its submitted-record provenance.
pub(in crate::derived::storage::editions) struct ValidatedClaimId {
    pub(in crate::derived::storage::editions) id: ClaimId,
    pub(in crate::derived::storage::editions) exact_submission: bool,
}

/// Validates a complete item without retaining a Claim carrier for an ID-only consumer.
///
/// Exact submitted bytes use the candidate ID. Other rows validate and read their original ID.
/// The caller owns the admitted error slot shared with the original checkpoint.
pub(in crate::derived::storage::editions) fn read_validated_claim_id<A>(
    bytes: &[u8],
    digest: &[u8; 32],
    candidates: &[Claim],
    memory: &ScopedMemory<'_, A>,
    mut checkpoint: &dyn Fn() -> Result<(), JournalError>,
    result: &RefCell<ClaimReadResult>,
) -> Result<ControlFlow<(), ValidatedClaimId>, ConsumerStop>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    let report = |source| result.borrow_mut().report(source);
    if crate::derived::checked_checkpoint(&mut checkpoint)
        .map_err(report)?
        .is_break()
    {
        return Ok(ControlFlow::Break(()));
    }
    if let Some(candidate) = find_candidate_claim(candidates, digest) {
        match match_candidate_after_checkpoint(bytes, candidate, memory, checkpoint)
            .map_err(report)?
        {
            ControlFlow::Continue(true) => {
                if crate::derived::projection_entry()
                    .map_err(report)?
                    .is_break()
                {
                    return Ok(ControlFlow::Break(()));
                }
                return Ok(ControlFlow::Continue(ValidatedClaimId {
                    id: candidate.id(),
                    exact_submission: true,
                }));
            }
            ControlFlow::Continue(false) => {
                // The different submitted bytes do not authorize the stored row.
                if crate::derived::checked_checkpoint(&mut checkpoint)
                    .map_err(report)?
                    .is_break()
                {
                    return Ok(ControlFlow::Break(()));
                }
            }
            ControlFlow::Break(()) => return Ok(ControlFlow::Break(())),
        }
    }
    let accepted = read_checked_claim_id_in(bytes, memory, checkpoint, result)?;
    if crate::derived::projection_entry()
        .map_err(report)?
        .is_break()
    {
        return Ok(ControlFlow::Break(()));
    }
    Ok(accepted.map_continue(|id| ValidatedClaimId {
        id,
        exact_submission: false,
    }))
}

impl<'source, A> ValidatedClaim<'source, '_, '_, A>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    pub(in crate::derived::storage::editions) fn id(
        &self,
    ) -> Result<ControlFlow<(), ClaimId>, JournalError> {
        if crate::derived::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        match &self.record {
            ClaimRecord::Submitted(claim) => Ok(ControlFlow::Continue(claim.id())),
            ClaimRecord::Stored(row) => stored_claim_id(row),
        }
    }

    pub(in crate::derived::storage::editions) fn matches_element(
        &self,
        expected: &[u8],
    ) -> Result<ControlFlow<(), bool>, JournalError> {
        if crate::derived::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        match &self.record {
            ClaimRecord::Submitted(claim) => {
                matches_submitted_element(claim, expected, self.memory).map_err(Into::into)
            }
            ClaimRecord::Stored(row) => stored_member(row, &["content", "element"])
                .map(|flow| flow.map_continue(|bytes| bytes == expected)),
        }
    }

    pub(in crate::derived::storage::editions) fn stored_element(
        &self,
    ) -> Result<ControlFlow<(), &'source [u8]>, JournalError> {
        match &self.record {
            ClaimRecord::Stored(row) => stored_member(row, &["content", "element"]),
            ClaimRecord::Submitted(_) => Err(DerivedError::UnreportedSourceInspection.into()),
        }
    }
}

/// Compares the admitted submission's canonical Element against the original index bytes.
pub(in crate::derived::storage::editions) fn matches_submitted_element<A>(
    claim: &Claim,
    expected: &[u8],
    memory: &ScopedMemory<'_, A>,
) -> Result<ControlFlow<(), bool>, DerivedError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    if precision_wire_model::projection_checkpoint()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let bytes = (size_of::<CompareSink<'_>>()
        + size_of::<Element>()
        + size_of::<Result<(), EmissionError>>()
        + size_of::<Result<ControlFlow<(), bool>, DerivedError>>()
        + size_of::<MemoryReservation<'_, '_, A>>()) as u64;
    let frame = memory.reserve(bytes);
    if precision_wire_model::projection_checkpoint()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let frame = frame.map_err(Into::<DerivedError>::into)?;
    let mut sink = CompareSink::new(expected);
    let matches = match emit_scoped(
        &claim.content().element(),
        EmissionMode::Identity,
        &mut sink,
    )
    .and_then(|()| sink.finish())
    {
        Ok(()) => true,
        Err(EmissionError::Mismatch) => false,
        Err(source) => return Err(source.into()),
    };
    drop(frame);
    if precision_wire_model::projection_checkpoint()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    Ok(ControlFlow::Continue(matches))
}

fn stored_claim_id<A>(
    row: &CheckedRow<'_, '_, '_, A, Claim>,
) -> Result<ControlFlow<(), ClaimId>, JournalError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    let bytes = precision_wire_model::checked_workspace_size(
        0,
        &[
            size_of::<Result<ClaimId, ClaimIdParseError>>(),
            size_of::<Result<ControlFlow<(), ClaimId>, JournalError>>(),
            size_of::<([u8; 32], &[u8], &str)>(),
            size_of::<MemoryReservation<'_, '_, A>>(),
        ],
    )
    .map_err(DerivedError::from)?;
    let frame = row.memory().reserve(bytes);
    if crate::derived::projection_entry()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let frame = frame.map_err(Into::<DerivedError>::into)?;
    let ControlFlow::Continue(bytes) = stored_member(row, &["id"])? else {
        return Ok(ControlFlow::Break(()));
    };
    let id = crate::derived::storage::stored_row::parse_stored_claim_id(bytes)
        .ok_or(DerivedError::UnreportedSourceInspection)?;
    drop(frame);
    if crate::derived::projection_entry()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    Ok(ControlFlow::Continue(id))
}

fn stored_member<'source, A>(
    row: &CheckedRow<'source, '_, '_, A, Claim>,
    names: &[&str],
) -> Result<ControlFlow<(), &'source [u8]>, JournalError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    if crate::derived::projection_entry()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let bytes = (size_of::<
        Result<
            ControlFlow<(), Option<Range<usize>>>,
            SourceError<A::Error, Infallible, JournalError>,
        >,
    >() + size_of::<Result<ControlFlow<(), &[u8]>, JournalError>>()) as u64;
    let frame = row.memory().reserve(bytes);
    if crate::derived::projection_entry()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let frame = frame.map_err(Into::<DerivedError>::into)?;
    let ControlFlow::Continue(span) = stored_member_span(row, names)? else {
        return Ok(ControlFlow::Break(()));
    };
    let bytes = span
        .and_then(|span| row.identity_bytes().get(span))
        .ok_or(DerivedError::UnreportedSourceInspection)?;
    drop(frame);
    if crate::derived::projection_entry()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    Ok(ControlFlow::Continue(bytes))
}

fn stored_member_span<A>(
    row: &CheckedRow<'_, '_, '_, A, Claim>,
    names: &[&str],
) -> Result<ControlFlow<(), Option<Range<usize>>>, JournalError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    row.object_member_span(names)
        .map_err(checked_replay_source_failure::<A>)
}
