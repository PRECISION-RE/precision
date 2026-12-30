use precision_claims::{ClaimId, Element, NamespaceId};
use precision_project_format::CountSink;
use precision_resource_bounds::ResourceAdmission;
use precision_resource_bounds::ScopedMemory;
use std::ops::ControlFlow;

use super::super::super::emission::{CanonicalEmissionError, EMISSION_FRAME_BYTES};
use super::super::namespace_candidate::NamespaceCandidate;
use super::CandidateItemsError;
use super::measurement::CandidateMeasurement;
use crate::derived::storage::RowKind;
use crate::derived::storage::namespace_measures::{NamespaceMeasures, ReservedNamespaceMeasures};
use crate::{DerivedError, JournalError};

const CLAIM_ORDER_WINDOW: usize = 2;

/// Measures an already ordered publication candidate without retaining serialized rows.
///
/// # Errors
/// Original resource/emission/checkpoint refusal or a nonincreasing claim identity.
pub(in crate::derived::storage::editions) fn measure_candidate<'candidate, 'memory, 'resources, A>(
    namespace: NamespaceId,
    held: impl Into<NamespaceCandidate<'candidate>>,
    memory: &'memory ScopedMemory<'resources, A>,
    checkpoint: &mut impl FnMut() -> Result<(), JournalError>,
) -> Result<ControlFlow<(), ReservedNamespaceMeasures<'memory, 'resources, A>>, CandidateItemsError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    if crate::derived::projection_entry()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let held = held.into();
    let reservation = memory.reserve(size_of::<ReservedNamespaceMeasures<'_, '_, A>>() as u64);
    if crate::derived::projection_entry()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let reservation = reservation
        .map_err(Into::<DerivedError>::into)
        .map_err(JournalError::from)?;
    {
        let order_frame = memory.reserve(
            (size_of::<(ClaimId, ClaimId)>()
                + size_of::<std::slice::Windows<'_, precision_claims::Claim>>()) as u64,
        );
        if crate::derived::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let _order = order_frame
            .map_err(Into::<DerivedError>::into)
            .map_err(JournalError::from)?;
        if crate::derived::checked_checkpoint(checkpoint)?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        for pair in held.claims.windows(CLAIM_ORDER_WINDOW) {
            if crate::derived::checked_checkpoint(checkpoint)?.is_break() {
                return Ok(ControlFlow::Break(()));
            }
            if let [previous, current] = pair
                && previous.id() >= current.id()
            {
                return Err(CandidateItemsError::ClaimOrder {
                    previous: previous.id(),
                    current: current.id(),
                });
            }
        }
    }
    let frame = memory.reserve(
        (EMISSION_FRAME_BYTES
            + size_of::<CandidateMeasurement>()
            + size_of::<Result<NamespaceMeasures, CandidateItemsError>>()
            + size_of::<CountSink>()
            + size_of::<Result<ControlFlow<()>, CanonicalEmissionError>>()
            + size_of::<(usize, u64, [u8; size_of::<u64>()])>()
            + size_of::<Element>()) as u64,
    );
    if crate::derived::projection_entry()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let _frame = frame
        .map_err(Into::<DerivedError>::into)
        .map_err(JournalError::from)?;
    let mut measured = CandidateMeasurement::new(namespace);
    for claim in held.claims {
        if measured
            .add_value(RowKind::Claim, claim.id().digest(), claim, checkpoint)?
            .is_break()
            || measured
                .add_indexes(&claim.content().element(), checkpoint)?
                .is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
    }
    if measured
        .add_ordinals(RowKind::Read, held.reads.observations(), checkpoint)?
        .is_break()
    {
        return Ok(ControlFlow::Break(()));
    }
    if let Some(qualification) = held.qualification
        && (measured
            .add_ordinals(RowKind::Reference, &qualification.references, checkpoint)?
            .is_break()
            || measured
                .add_ordinals(RowKind::ReturnRead, &qualification.return_reads, checkpoint)?
                .is_break()
            || measured
                .add_ordinals(
                    RowKind::ReturnQuery,
                    &qualification.return_queries,
                    checkpoint,
                )?
                .is_break()
            || measured
                .add_ordinals(RowKind::Refusal, &qualification.refusals, checkpoint)?
                .is_break())
    {
        return Ok(ControlFlow::Break(()));
    }
    Ok(ControlFlow::Continue(
        ReservedNamespaceMeasures::from_admitted(measured.finish(&held)?, reservation),
    ))
}
