use precision_binary_model::InputIdentity;
use precision_resource_bounds::{MemoryReservation, ResourceAdmission, ScopedMemory};

use super::assessed_claim::AssessedClaim;
use super::assessed_group::AssessedGroup;
use super::resolution_admission_error::ResolutionAdmissionError;
use super::unique_claims::UniqueClaims;
use crate::{FactKey, Policy};

/// Assessed claims in fact and claim identity order under their original workspace.
pub(super) struct AssessedClaims<'claims, 'memory, 'resources, A: ResourceAdmission + ?Sized> {
    entries: Vec<AssessedClaim<'claims>>,
    memory: &'memory ScopedMemory<'resources, A>,
    _reservation: MemoryReservation<'memory, 'resources, A>,
    _frame: MemoryReservation<'memory, 'resources, A>,
}

impl<'claims, 'memory, 'resources, A: ResourceAdmission + ?Sized>
    AssessedClaims<'claims, 'memory, 'resources, A>
{
    /// Original workspace shared by each assessed fact group.
    pub(super) fn memory(&self) -> &'memory ScopedMemory<'resources, A> {
        self.memory
    }

    /// Assesses the complete ordered input without detaching it from its admission.
    pub(super) fn collect<E>(
        claims: UniqueClaims<'claims, 'memory, 'resources, A>,
        policy: &Policy,
        analysed: &[InputIdentity],
        checkpoint: &mut impl FnMut() -> Result<(), E>,
    ) -> Result<Self, ResolutionAdmissionError<E>>
    where
        E: std::error::Error + From<A::Error> + 'static,
    {
        let claims = claims.order_by_fact(checkpoint)?;
        let memory = claims.memory();
        checkpoint().map_err(ResolutionAdmissionError::Stopped)?;
        let frame = memory
            .reserve(size_of::<Self>() as u64)
            .map_err(E::from)
            .map_err(ResolutionAdmissionError::Stopped)?;
        let bytes = memory
            .checked_product(
                claims.entries().len() as u64,
                size_of::<AssessedClaim<'_>>() as u64,
            )
            .map_err(E::from)
            .map_err(ResolutionAdmissionError::Stopped)?;
        let reservation = memory
            .reserve(bytes)
            .map_err(E::from)
            .map_err(ResolutionAdmissionError::Stopped)?;
        let mut entries = Vec::new();
        entries
            .try_reserve_exact(claims.entries().len())
            .map_err(ResolutionAdmissionError::Allocation)?;
        for &(claim, status) in claims.entries() {
            checkpoint().map_err(ResolutionAdmissionError::Stopped)?;
            let assessed = AssessedClaim::checked(claim, status, policy, analysed, checkpoint)
                .map_err(ResolutionAdmissionError::Stopped)?;
            entries.push(assessed);
        }
        Ok(Self {
            entries,
            memory,
            _reservation: reservation,
            _frame: frame,
        })
    }

    /// Returns the next complete fact group after checkpointing its bounded traversal.
    #[expect(
        clippy::indexing_slicing,
        reason = "the group bounds stay within the entries"
    )]
    pub(super) fn next_group<E>(
        &self,
        cursor: &mut usize,
        checkpoint: &mut impl FnMut() -> Result<(), E>,
    ) -> Result<
        Option<(FactKey, AssessedGroup<'_, 'claims, 'memory, 'resources, A>)>,
        ResolutionAdmissionError<E>,
    >
    where
        E: std::error::Error + From<A::Error> + 'static,
    {
        checkpoint().map_err(ResolutionAdmissionError::Stopped)?;
        if *cursor >= self.entries.len() {
            return Ok(None);
        }
        let start = *cursor;
        let fact = self.entries[start].claim.content().fact();
        let mut end = start + 1;
        while end < self.entries.len() {
            checkpoint().map_err(ResolutionAdmissionError::Stopped)?;
            if self.entries[end].claim.content().fact() != fact {
                break;
            }
            end += 1;
        }
        let frame = self
            .memory
            .reserve(size_of::<AssessedGroup<'_, 'claims, 'memory, 'resources, A>>() as u64)
            .map_err(E::from)
            .map_err(ResolutionAdmissionError::Stopped)?;
        let group = AssessedGroup {
            entries: &self.entries[start..end],
            fact,
            memory: self.memory,
            _frame: frame,
        };
        *cursor = end;
        Ok(Some((fact, group)))
    }
}
