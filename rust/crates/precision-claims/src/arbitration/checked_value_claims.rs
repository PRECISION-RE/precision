use precision_resource_bounds::{MemoryReservation, ResourceAdmission, ScopedMemory};

use super::assessed_claim::{AssessedClaim, Assessment};
use super::claim_standing::ClaimStanding;
use super::resolution_admission_error::ResolutionAdmissionError;
use super::scoped_claim_standings::ScopedClaimStandings;
use super::value_proposal::ValueProposal;
use crate::Claim;

/// Admitted ranked proposals and standings for one actual fact group.
pub(super) struct CheckedValueClaims<'claims, 'memory, 'resources, A: ResourceAdmission + ?Sized, T>
{
    pub(super) standings: ScopedClaimStandings<'memory, 'resources, A>,
    pub(super) proposals: Vec<ValueProposal<'claims, T>>,
    pub(super) memory: &'memory ScopedMemory<'resources, A>,
    pub(super) reservation: MemoryReservation<'memory, 'resources, A>,
    pub(super) frame: MemoryReservation<'memory, 'resources, A>,
}

impl<'claims, 'memory, 'resources, A: ResourceAdmission + ?Sized, T>
    CheckedValueClaims<'claims, 'memory, 'resources, A, T>
{
    /// Selects the same live proposals under the original workspace and checkpoint.
    pub(super) fn collect<E>(
        assessed: &[AssessedClaim<'claims>],
        memory: &'memory ScopedMemory<'resources, A>,
        select: &mut impl FnMut(
            &'claims Claim,
            &mut dyn FnMut() -> Result<(), E>,
        ) -> Result<Option<&'claims T>, E>,
        checkpoint: &mut impl FnMut() -> Result<(), E>,
    ) -> Result<Self, ResolutionAdmissionError<E>>
    where
        E: std::error::Error + From<A::Error> + 'static,
    {
        checkpoint().map_err(ResolutionAdmissionError::Stopped)?;
        let frame_bytes =
            size_of::<Self>() - size_of::<ScopedClaimStandings<'memory, 'resources, A>>();
        let frame = memory
            .reserve(frame_bytes as u64)
            .map_err(E::from)
            .map_err(ResolutionAdmissionError::Stopped)?;
        let suppressed = super::checked_precedence::suppressed(assessed, None, memory, checkpoint)?;
        let mut standings = ScopedClaimStandings::new(assessed.len(), memory, checkpoint)?;
        let mut reservation = memory.empty_reservation();
        let mut proposals = Vec::new();
        for entry in assessed {
            checkpoint().map_err(ResolutionAdmissionError::Stopped)?;
            let identity = entry.claim.id();
            if let Some(standing) = entry.assessment.standing_out_of_play() {
                standings = standings.insert(identity, standing, checkpoint)?;
                continue;
            }
            let Assessment::Live(rank) = entry.assessment else {
                continue;
            };
            if suppressed
                .contains(identity, checkpoint)
                .map_err(ResolutionAdmissionError::Stopped)?
            {
                standings = standings.insert(identity, ClaimStanding::Overruled, checkpoint)?;
                continue;
            }
            if let Some(value) =
                select(entry.claim, checkpoint).map_err(ResolutionAdmissionError::Stopped)?
            {
                if proposals.len() == proposals.capacity() {
                    let required =
                        super::checked_entry_count::checked_increment(proposals.len(), memory)?;
                    let capacity = proposals
                        .capacity()
                        .checked_add(proposals.capacity())
                        .filter(|capacity| *capacity >= required)
                        .unwrap_or(required);
                    let scratch = memory
                        .reserve(
                            (size_of::<Vec<ValueProposal<'_, T>>>()
                                + size_of::<std::vec::IntoIter<ValueProposal<'_, T>>>()
                                + size_of::<MemoryReservation<'_, '_, A>>())
                                as u64,
                        )
                        .map_err(E::from)
                        .map_err(ResolutionAdmissionError::Stopped)?;
                    let bytes = memory
                        .checked_product(capacity as u64, size_of::<ValueProposal<'_, T>>() as u64)
                        .map_err(E::from)
                        .map_err(ResolutionAdmissionError::Stopped)?;
                    let next_reservation = memory
                        .reserve(bytes)
                        .map_err(E::from)
                        .map_err(ResolutionAdmissionError::Stopped)?;
                    let mut replacement = Vec::new();
                    replacement
                        .try_reserve_exact(capacity)
                        .map_err(ResolutionAdmissionError::Allocation)?;
                    for proposal in proposals {
                        checkpoint().map_err(ResolutionAdmissionError::Stopped)?;
                        replacement.push(proposal);
                    }
                    proposals = replacement;
                    reservation = next_reservation;
                    drop(scratch);
                }
                proposals.push(ValueProposal {
                    claim: identity,
                    value,
                    rank,
                    evidence: entry.ranked_evidence,
                });
            } else {
                standings = standings.insert(identity, ClaimStanding::Unranked, checkpoint)?;
            }
        }
        Ok(Self {
            standings,
            proposals,
            memory,
            reservation,
            frame,
        })
    }

    /// Standings already established before value arbitration.
    pub(super) fn standings(&self) -> &super::claim_standings::ClaimStandings {
        self.standings.standings()
    }

    pub(super) fn retire_inline_frames(&mut self) {
        self.standings.retire_inline_frame();
        self.frame.release_all();
    }

    /// Ranked borrowed proposals, kept under the original admission.
    pub(super) fn proposals(&self) -> &[ValueProposal<'claims, T>] {
        &self.proposals
    }

    /// Resolves the ranked contest while retaining the same proposal owner.
    pub(super) fn contest<E>(
        self,
        compare: &mut impl FnMut(
            &T,
            &T,
            &mut dyn FnMut() -> Result<(), E>,
        ) -> Result<std::cmp::Ordering, E>,
        checkpoint: &mut impl FnMut() -> Result<(), E>,
    ) -> Result<
        super::checked_value_contest::CheckedValueContest<'claims, 'memory, 'resources, A, T>,
        ResolutionAdmissionError<E>,
    >
    where
        E: std::error::Error + From<A::Error> + 'static,
    {
        super::checked_value_contest::CheckedValueContest::decide(self, compare, checkpoint)
    }

    /// Applies the caller's fallible constraint before ranking automatic proposals.
    pub(super) fn constrained_contest<E>(
        self,
        contradicts: &mut impl FnMut(
            &T,
            &mut dyn FnMut() -> Result<(), E>,
        ) -> Result<bool, ResolutionAdmissionError<E>>,
        compare: &mut impl FnMut(
            &T,
            &T,
            &mut dyn FnMut() -> Result<(), E>,
        ) -> Result<std::cmp::Ordering, E>,
        checkpoint: &mut impl FnMut() -> Result<(), E>,
    ) -> Result<
        super::checked_value_contest::CheckedValueContest<'claims, 'memory, 'resources, A, T>,
        ResolutionAdmissionError<E>,
    >
    where
        E: std::error::Error + From<A::Error> + 'static,
    {
        super::checked_value_contest::CheckedValueContest::decide_constrained(
            self,
            contradicts,
            compare,
            checkpoint,
        )
    }

    /// Refutes automatic values only when the caller's witness is present.
    pub(super) fn refutable_contest<E>(
        self,
        refuting: Option<&T>,
        compare: &mut impl FnMut(
            &T,
            &T,
            &mut dyn FnMut() -> Result<(), E>,
        ) -> Result<std::cmp::Ordering, E>,
        checkpoint: &mut impl FnMut() -> Result<(), E>,
    ) -> Result<
        super::checked_value_contest::CheckedValueContest<'claims, 'memory, 'resources, A, T>,
        ResolutionAdmissionError<E>,
    >
    where
        E: std::error::Error + From<A::Error> + 'static,
    {
        super::checked_value_contest::CheckedValueContest::decide_refutable(
            self, refuting, compare, checkpoint,
        )
    }
}
