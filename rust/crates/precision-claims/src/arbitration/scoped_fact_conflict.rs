use std::cmp::Ordering;

use precision_resource_bounds::{MemoryReservation, ResourceAdmission};

use super::checked_value_contest::CheckedValueContest;
use super::conflict::Conflict;
use super::conflict_category::ConflictCategory;
use super::conflict_id::ConflictId;
use super::conflict_outcome::ConflictOutcome;
use super::resolution_admission_error::ResolutionAdmissionError;
use crate::{ClaimId, ConflictMember, FactKey};

/// An optional fact conflict retaining its original memory reservations.
pub(super) struct ScopedFactConflict<'memory, 'resources, A: ResourceAdmission + ?Sized> {
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "gap: no production path reads the conflicts of the checked resolution yet; the parity tests do"
        )
    )]
    conflict: Option<Conflict>,
    _reservation: MemoryReservation<'memory, 'resources, A>,
    frame: MemoryReservation<'memory, 'resources, A>,
}

impl<'memory, 'resources, A: ResourceAdmission + ?Sized>
    ScopedFactConflict<'memory, 'resources, A>
{
    /// Constructs conflict evidence with fallible semantic comparisons.
    #[expect(
        clippy::indexing_slicing,
        reason = "the contenders are positions of the proposals"
    )]
    #[expect(
        clippy::too_many_lines,
        reason = "one admission and the releases of its guards stay in one body, where their order reads"
    )]
    pub(super) fn from_contest<T, E>(
        fact: FactKey,
        member: Option<ConflictMember>,
        contest: &CheckedValueContest<'_, 'memory, 'resources, A, T>,
        compare: &mut impl FnMut(&T, &T, &mut dyn FnMut() -> Result<(), E>) -> Result<Ordering, E>,
        checkpoint: &mut impl FnMut() -> Result<(), E>,
    ) -> Result<Self, ResolutionAdmissionError<E>>
    where
        E: std::error::Error + From<A::Error> + 'static,
    {
        checkpoint().map_err(ResolutionAdmissionError::Stopped)?;
        let memory = contest.claims.memory;
        let frame = memory
            .reserve(size_of::<Self>() as u64)
            .map_err(E::from)
            .map_err(ResolutionAdmissionError::Stopped)?;
        let _scratch = memory
            .reserve(
                (size_of::<[Vec<ClaimId>; 2]>()
                    + size_of::<ConflictOutcome>()
                    + size_of::<[Option<&T>; 2]>()
                    + size_of::<ConflictId>()
                    + size_of::<MemoryReservation<'_, '_, A>>()) as u64,
            )
            .map_err(E::from)
            .map_err(ResolutionAdmissionError::Stopped)?;
        let mut reservation = memory.empty_reservation();
        let proposals = &contest.claims.proposals;
        let mut first = None;
        let mut disagreement = false;
        for proposal in proposals {
            checkpoint().map_err(ResolutionAdmissionError::Stopped)?;
            if let Some(value) = first {
                if compare(value, proposal.value, checkpoint)
                    .map_err(ResolutionAdmissionError::Stopped)?
                    != Ordering::Equal
                {
                    disagreement = true;
                    break;
                }
            } else {
                first = Some(proposal.value);
            }
        }
        let conflict = if disagreement {
            let bytes = memory
                .checked_product(proposals.len() as u64, size_of::<ClaimId>() as u64)
                .map_err(E::from)
                .map_err(ResolutionAdmissionError::Stopped)?;
            reservation
                .grow(bytes)
                .map_err(E::from)
                .map_err(ResolutionAdmissionError::Stopped)?;
            let mut participants = Vec::new();
            participants
                .try_reserve_exact(proposals.len())
                .map_err(ResolutionAdmissionError::Allocation)?;
            for proposal in proposals {
                checkpoint().map_err(ResolutionAdmissionError::Stopped)?;
                participants.push(proposal.claim);
            }
            let mut winner = None;
            let mut tied = false;
            for &index in &contest.contenders {
                checkpoint().map_err(ResolutionAdmissionError::Stopped)?;
                let value = proposals[index].value;
                if let Some(previous) = winner {
                    if compare(previous, value, checkpoint)
                        .map_err(ResolutionAdmissionError::Stopped)?
                        != Ordering::Equal
                    {
                        tied = true;
                        break;
                    }
                } else {
                    winner = Some(value);
                }
            }
            let chosen = winner.is_some() && !tied;
            let category = if contest.refuted() {
                ConflictCategory::Refutation
            } else if contest.pinned() {
                if chosen {
                    ConflictCategory::DecisionContested
                } else {
                    ConflictCategory::HumanDecisionsDisagree
                }
            } else {
                ConflictCategory::EvidenceDisagreement
            };
            let outcome = if chosen {
                let bytes = memory
                    .checked_product(contest.contenders.len() as u64, size_of::<ClaimId>() as u64)
                    .map_err(E::from)
                    .map_err(ResolutionAdmissionError::Stopped)?;
                reservation
                    .grow(bytes)
                    .map_err(E::from)
                    .map_err(ResolutionAdmissionError::Stopped)?;
                let mut claims = Vec::new();
                claims
                    .try_reserve_exact(contest.contenders.len())
                    .map_err(ResolutionAdmissionError::Allocation)?;
                for &index in &contest.contenders {
                    checkpoint().map_err(ResolutionAdmissionError::Stopped)?;
                    claims.push(proposals[index].claim);
                }
                ConflictOutcome::Chosen { claims }
            } else {
                ConflictOutcome::Unresolved
            };
            checkpoint().map_err(ResolutionAdmissionError::Stopped)?;
            let _hasher = memory
                .reserve(size_of::<crate::claims::IdHasher>() as u64)
                .map_err(E::from)
                .map_err(ResolutionAdmissionError::Stopped)?;
            let id = match member {
                Some(member) => ConflictId::derive_member_checked(
                    &fact,
                    category,
                    &participants,
                    member,
                    checkpoint,
                ),
                None => ConflictId::derive_checked(&fact, category, &participants, checkpoint),
            }
            .map_err(ResolutionAdmissionError::Stopped)?;
            Some(
                Conflict::builder()
                    .id(id)
                    .fact(fact)
                    .category(category)
                    .maybe_member(member)
                    .outcome(outcome)
                    .claims(participants)
                    .build(),
            )
        } else {
            None
        };
        Ok(Self {
            conflict,
            _reservation: reservation,
            frame,
        })
    }

    /// Conflict evidence while its reservations remain live.
    #[cfg(test)]
    pub(super) fn conflict(&self) -> Option<&Conflict> {
        self.conflict.as_ref()
    }

    pub(super) fn retire_inline_frame(&mut self) {
        self.frame.release_all();
    }
}
