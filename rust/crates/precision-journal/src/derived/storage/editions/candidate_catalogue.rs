use precision_claims::NamespaceId;
use precision_resource_bounds::ResourceAdmission;
use precision_resource_bounds::{MemoryReservation, ScopedMemory};
use std::ops::ControlFlow;

use super::candidate_items::{CandidateItemsError, measure_candidate};
use crate::JournalError;
use crate::derived::storage::NamespaceHeader;
use crate::derived::storage::namespace_measures::ReservedNamespaceMeasures;
use crate::derived::{
    CatalogNamespace, DerivedError, DerivedNamespace, NamespaceState, Part, PendingCause,
};

/// Catalogue metadata with its measures and the reservation of its header.
type PreparedCandidate<'memory, 'resources, A> = (
    CatalogNamespace,
    ReservedNamespaceMeasures<'memory, 'resources, A>,
    MemoryReservation<'memory, 'resources, A>,
);

/// Constructs catalogue metadata from admitted, streamed candidate measurements.
pub(crate) fn prepare_candidate_catalogue<'memory, 'resources, A>(
    namespace: NamespaceId,
    held: DerivedNamespace,
    memory: &'memory ScopedMemory<'resources, A>,
    checkpoint: &mut impl FnMut() -> Result<(), JournalError>,
) -> Result<ControlFlow<(), PreparedCandidate<'memory, 'resources, A>>, JournalError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    if crate::derived::checked_checkpoint(checkpoint)?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let header_reservation = memory.reserve(size_of::<CatalogNamespace>() as u64);
    if crate::derived::projection_entry()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let header_reservation = header_reservation.map_err(Into::<DerivedError>::into)?;
    let ControlFlow::Continue(measured) = measure_candidate(namespace, &held, memory, checkpoint)
        .map_err(|error| match error {
        CandidateItemsError::Source(source) => source,
        other => {
            let source: Box<dyn std::error::Error + Send + Sync> = Box::new(other);
            JournalError::from(DerivedError::CandidatePreparation(source.into()))
        }
    })?
    else {
        return Ok(ControlFlow::Break(()));
    };
    let facts = measured.measures();
    let content_digest = facts.content_digest;
    let confirmed_content_digest = if held.read_revision.is_some()
        && !matches!(
            held.state,
            NamespaceState::Pending {
                cause: PendingCause::BaselineUnavailable { .. }
            }
        ) {
        Some(content_digest)
    } else {
        None
    };
    let header = NamespaceHeader {
        recipe: held.recipe,
        state: held.state,
        read_revision: held.read_revision,
        mapping: held.qualification.as_ref().map(|value| value.mapping),
        evidence: held.evidence,
        bytes: facts.bytes,
        memory: facts.memory,
        counts: facts.counts,
        content_digest,
        confirmed_content_digest,
    };
    Ok(ControlFlow::Continue((
        CatalogNamespace {
            header,
            claims: Part::Loaded(held.claims),
            reads: Part::Loaded(held.reads),
            qualification: Part::Loaded(held.qualification),
        },
        measured,
        header_reservation,
    )))
}
