use std::cmp::Ordering;

use precision_resource_bounds::{MemoryReservation, ResourceAdmission};

use super::checked_value_claims::CheckedValueClaims;
use super::resolution_admission_error::ResolutionAdmissionError;
use crate::ClaimStanding;

/// Test of one value against the refuting evidence, under the checkpoint of the caller.
type Contradicts<'call, T, E> = dyn FnMut(&T, &mut dyn FnMut() -> Result<(), E>) -> Result<bool, ResolutionAdmissionError<E>>
    + 'call;

/// Admitted ranked contenders and their original proposal owner.
pub(super) struct CheckedValueContest<
    'claims,
    'memory,
    'resources,
    A: ResourceAdmission + ?Sized,
    T,
> {
    pub(super) claims: CheckedValueClaims<'claims, 'memory, 'resources, A, T>,
    pub(super) contenders: Vec<usize>,
    pub(super) pinned: bool,
    pub(super) refuted: bool,
    _reservation: MemoryReservation<'memory, 'resources, A>,
    frame: MemoryReservation<'memory, 'resources, A>,
}

impl<'claims, 'memory, 'resources, A: ResourceAdmission + ?Sized, T>
    CheckedValueContest<'claims, 'memory, 'resources, A, T>
{
    /// Ranks values with a caller-owned fallible semantic comparison.
    pub(super) fn decide<E>(
        claims: CheckedValueClaims<'claims, 'memory, 'resources, A, T>,
        compare: &mut impl FnMut(&T, &T, &mut dyn FnMut() -> Result<(), E>) -> Result<Ordering, E>,
        checkpoint: &mut impl FnMut() -> Result<(), E>,
    ) -> Result<Self, ResolutionAdmissionError<E>>
    where
        E: std::error::Error + From<A::Error> + 'static,
    {
        Self::decide_inner(claims, None, None, compare, checkpoint)
    }

    /// Refutes contradicted automatic values while retaining pinned decisions.
    pub(super) fn decide_constrained<E>(
        claims: CheckedValueClaims<'claims, 'memory, 'resources, A, T>,
        contradicts: &mut impl FnMut(
            &T,
            &mut dyn FnMut() -> Result<(), E>,
        ) -> Result<bool, ResolutionAdmissionError<E>>,
        compare: &mut impl FnMut(&T, &T, &mut dyn FnMut() -> Result<(), E>) -> Result<Ordering, E>,
        checkpoint: &mut impl FnMut() -> Result<(), E>,
    ) -> Result<Self, ResolutionAdmissionError<E>>
    where
        E: std::error::Error + From<A::Error> + 'static,
    {
        Self::decide_inner(claims, Some(contradicts), None, compare, checkpoint)
    }

    /// Refutes automatic alternatives when the indicated evidence is present.
    pub(super) fn decide_refutable<E>(
        claims: CheckedValueClaims<'claims, 'memory, 'resources, A, T>,
        refuting: Option<&T>,
        compare: &mut impl FnMut(&T, &T, &mut dyn FnMut() -> Result<(), E>) -> Result<Ordering, E>,
        checkpoint: &mut impl FnMut() -> Result<(), E>,
    ) -> Result<Self, ResolutionAdmissionError<E>>
    where
        E: std::error::Error + From<A::Error> + 'static,
    {
        Self::decide_inner(claims, None, refuting, compare, checkpoint)
    }

    #[expect(
        clippy::indexing_slicing,
        reason = "the marks, the contenders and the winner are positions of the proposals"
    )]
    #[expect(
        clippy::too_many_lines,
        reason = "one admission and the releases of its guards stay in one body, where their order reads"
    )]
    fn decide_inner<E>(
        claims: CheckedValueClaims<'claims, 'memory, 'resources, A, T>,
        mut contradicts: Option<&mut Contradicts<'_, T, E>>,
        refuting: Option<&T>,
        compare: &mut impl FnMut(&T, &T, &mut dyn FnMut() -> Result<(), E>) -> Result<Ordering, E>,
        checkpoint: &mut impl FnMut() -> Result<(), E>,
    ) -> Result<Self, ResolutionAdmissionError<E>>
    where
        E: std::error::Error + From<A::Error> + 'static,
    {
        use crate::policies::Rank;

        checkpoint().map_err(ResolutionAdmissionError::Stopped)?;
        let CheckedValueClaims {
            mut standings,
            proposals,
            memory,
            reservation: claims_reservation,
            frame: claims_frame,
        } = claims;
        let mut has_refuter = false;
        if let Some(refuting) = refuting {
            for proposal in &proposals {
                checkpoint().map_err(ResolutionAdmissionError::Stopped)?;
                if compare(proposal.value, refuting, checkpoint)
                    .map_err(ResolutionAdmissionError::Stopped)?
                    == Ordering::Equal
                {
                    has_refuter = true;
                    break;
                }
            }
        }
        let mut pinned = false;
        for proposal in &proposals {
            checkpoint().map_err(ResolutionAdmissionError::Stopped)?;
            if proposal.rank == Rank::Pinned {
                pinned = true;
                break;
            }
        }
        let eligibility_frame = memory
            .reserve(
                (size_of::<Option<Vec<u8>>>()
                    + size_of::<Option<MemoryReservation<'_, '_, A>>>()
                    + size_of::<MemoryReservation<'_, '_, A>>()) as u64,
            )
            .map_err(E::from)
            .map_err(ResolutionAdmissionError::Stopped)?;
        let mut eligible = None;
        let mut eligibility_reservation = None;
        let mut refuted = false;
        if !pinned && (contradicts.is_some() || has_refuter) {
            let bytes = memory
                .checked_product(proposals.len() as u64, size_of::<u8>() as u64)
                .map_err(E::from)
                .map_err(ResolutionAdmissionError::Stopped)?;
            let reservation = memory
                .reserve(bytes)
                .map_err(E::from)
                .map_err(ResolutionAdmissionError::Stopped)?;
            let mut accepted = Vec::new();
            accepted
                .try_reserve_exact(proposals.len())
                .map_err(ResolutionAdmissionError::Allocation)?;
            for proposal in &proposals {
                checkpoint().map_err(ResolutionAdmissionError::Stopped)?;
                let rejected = if let Some(predicate) = contradicts.as_deref_mut() {
                    predicate(proposal.value, checkpoint)?
                } else if let Some(refuting) = refuting {
                    compare(proposal.value, refuting, checkpoint)
                        .map_err(ResolutionAdmissionError::Stopped)?
                        != Ordering::Equal
                } else {
                    false
                };
                if rejected {
                    standings =
                        standings.insert(proposal.claim, ClaimStanding::Overruled, checkpoint)?;
                    refuted = true;
                }
                accepted.push(u8::from(!rejected));
            }
            eligible = Some(accepted);
            eligibility_reservation = Some(reservation);
        }
        let frame_bytes =
            size_of::<Self>() - size_of::<CheckedValueClaims<'claims, 'memory, 'resources, A, T>>();
        let frame = memory
            .reserve(frame_bytes as u64)
            .map_err(E::from)
            .map_err(ResolutionAdmissionError::Stopped)?;
        let bytes = memory
            .checked_product(proposals.len() as u64, size_of::<usize>() as u64)
            .map_err(E::from)
            .map_err(ResolutionAdmissionError::Stopped)?;
        let mut reservation = memory
            .reserve(bytes)
            .map_err(E::from)
            .map_err(ResolutionAdmissionError::Stopped)?;
        let mut contenders = Vec::new();
        contenders
            .try_reserve_exact(proposals.len())
            .map_err(ResolutionAdmissionError::Allocation)?;
        checkpoint().map_err(ResolutionAdmissionError::Stopped)?;
        let scratch_frame = memory
            .reserve(
                (size_of::<Vec<usize>>() + size_of::<[MemoryReservation<'_, '_, A>; 2]>()) as u64,
            )
            .map_err(E::from)
            .map_err(ResolutionAdmissionError::Stopped)?;
        let mut scratch_reservation = memory
            .reserve(bytes)
            .map_err(E::from)
            .map_err(ResolutionAdmissionError::Stopped)?;
        let mut scratch = Vec::new();
        scratch
            .try_reserve_exact(proposals.len())
            .map_err(ResolutionAdmissionError::Allocation)?;
        let mut best = None;
        for (index, proposal) in proposals.iter().enumerate() {
            checkpoint().map_err(ResolutionAdmissionError::Stopped)?;
            if eligible
                .as_ref()
                .is_none_or(|accepted| accepted[index] != 0)
                && (!pinned || proposal.rank == Rank::Pinned)
            {
                let key = proposal.key();
                if best.is_none_or(|current| key < current) {
                    best = Some(key);
                }
            }
        }
        for (index, proposal) in proposals.iter().enumerate() {
            checkpoint().map_err(ResolutionAdmissionError::Stopped)?;
            if eligible
                .as_ref()
                .is_none_or(|accepted| accepted[index] != 0)
                && Some(proposal.key()) == best
            {
                contenders.push(index);
            }
        }
        sort_indices(
            &mut contenders,
            &mut reservation,
            &mut scratch,
            &mut scratch_reservation,
            &proposals,
            compare,
            checkpoint,
        )?;
        let mut tied = false;
        for pair in contenders.windows(2) {
            checkpoint().map_err(ResolutionAdmissionError::Stopped)?;
            if compare(
                proposals[pair[0]].value,
                proposals[pair[1]].value,
                checkpoint,
            )
            .map_err(ResolutionAdmissionError::Stopped)?
                != Ordering::Equal
            {
                tied = true;
                break;
            }
        }
        let winner = if tied {
            None
        } else {
            contenders.first().copied()
        };
        for (index, proposal) in proposals.iter().enumerate() {
            checkpoint().map_err(ResolutionAdmissionError::Stopped)?;
            if eligible
                .as_ref()
                .is_some_and(|accepted| accepted[index] == 0)
                || Some(proposal.key()) == best
            {
                continue;
            }
            let supports_winner = match winner {
                Some(winner) => {
                    compare(proposal.value, proposals[winner].value, checkpoint)
                        .map_err(ResolutionAdmissionError::Stopped)?
                        == Ordering::Equal
                }
                None => false,
            };
            if supports_winner {
                contenders.push(index);
            } else {
                standings =
                    standings.insert(proposal.claim, ClaimStanding::Overruled, checkpoint)?;
            }
        }
        sort_indices(
            &mut contenders,
            &mut reservation,
            &mut scratch,
            &mut scratch_reservation,
            &proposals,
            compare,
            checkpoint,
        )?;
        let standing = if tied {
            ClaimStanding::Tied
        } else {
            ClaimStanding::Effective
        };
        for &index in &contenders {
            checkpoint().map_err(ResolutionAdmissionError::Stopped)?;
            standings = standings.insert(proposals[index].claim, standing, checkpoint)?;
        }
        drop(scratch);
        drop(scratch_reservation);
        drop(scratch_frame);
        drop(eligible);
        drop(eligibility_reservation);
        drop(eligibility_frame);
        Ok(Self {
            claims: CheckedValueClaims {
                standings,
                proposals,
                memory,
                reservation: claims_reservation,
                frame: claims_frame,
            },
            contenders,
            pinned,
            refuted,
            _reservation: reservation,
            frame,
        })
    }

    /// Delivers the next ranked proposal under the original caller checkpoint.
    #[cfg(test)]
    pub(super) fn next_contender<E>(
        &self,
        cursor: &mut usize,
        checkpoint: &mut impl FnMut() -> Result<(), E>,
    ) -> Result<Option<&super::value_proposal::ValueProposal<'claims, T>>, E> {
        checkpoint()?;
        let Some(index) = self.contenders.get(*cursor) else {
            return Ok(None);
        };
        *cursor += 1;
        Ok(Some(&self.claims.proposals[*index]))
    }

    /// Standings retained with the original proposal account.
    pub(super) fn standings(&self) -> &super::claim_standings::ClaimStandings {
        self.claims.standings.standings()
    }

    pub(super) fn retire_inline_frames(&mut self) {
        self.claims.retire_inline_frames();
        self.frame.release_all();
    }

    /// Whether a human-pinned value participated.
    pub(super) fn pinned(&self) -> bool {
        self.pinned
    }

    /// Whether a non-pinned proposal was refuted by the constraint.
    pub(super) fn refuted(&self) -> bool {
        self.refuted
    }
}

/// Stable fallible ordering of proposal indices under already admitted buffers.
#[expect(
    clippy::indexing_slicing,
    reason = "the sorted indices are positions of the proposals"
)]
fn sort_indices<
    'memory,
    'resources,
    A: ResourceAdmission + ?Sized,
    T,
    E: std::error::Error + 'static,
>(
    indices: &mut Vec<usize>,
    reservation: &mut MemoryReservation<'memory, 'resources, A>,
    scratch: &mut Vec<usize>,
    scratch_reservation: &mut MemoryReservation<'memory, 'resources, A>,
    proposals: &[super::value_proposal::ValueProposal<'_, T>],
    compare: &mut impl FnMut(&T, &T, &mut dyn FnMut() -> Result<(), E>) -> Result<Ordering, E>,
    checkpoint: &mut impl FnMut() -> Result<(), E>,
) -> Result<(), ResolutionAdmissionError<E>> {
    super::ordered_index_sort::sort_indices(
        indices,
        reservation,
        scratch,
        scratch_reservation,
        &mut |left, right, checkpoint| {
            let ordering = compare(proposals[left].value, proposals[right].value, checkpoint)
                .map_err(ResolutionAdmissionError::Stopped)?;
            Ok(ordering.then_with(|| proposals[left].claim.cmp(&proposals[right].claim)))
        },
        checkpoint,
    )
}
