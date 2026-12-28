use precision_resource_bounds::{MemoryReservation, ResourceAdmission, ScopedMemory};

use super::super::conflict_outcome::ConflictOutcome;
use super::super::ordered_identity_merge;
use super::super::resolution_admission_error::ResolutionAdmissionError;
use crate::ClaimId;

const PARTICIPANT_SOURCE_GROUPS: usize = 3;

/// Chosen and distinct participating identities under their original account.
pub(in crate::arbitration) struct ScopedConstraintParticipants<
    'memory,
    'resources,
    A: ResourceAdmission + ?Sized,
> {
    outcome: ConflictOutcome,
    claims: Vec<ClaimId>,
    _chosen: MemoryReservation<'memory, 'resources, A>,
    _claims: MemoryReservation<'memory, 'resources, A>,
    _frame: MemoryReservation<'memory, 'resources, A>,
}

impl<'memory, 'resources, A: ResourceAdmission + ?Sized>
    ScopedConstraintParticipants<'memory, 'resources, A>
{
    /// Retains the chosen support and the union of ordered participant sources.
    pub(in crate::arbitration) fn collect<E>(
        chosen: Option<&[ClaimId]>,
        source_counts: [usize; PARTICIPANT_SOURCE_GROUPS],
        value_at: &impl Fn(usize, usize) -> Option<ClaimId>,
        memory: &'memory ScopedMemory<'resources, A>,
        checkpoint: &mut impl FnMut() -> Result<(), E>,
    ) -> Result<Self, ResolutionAdmissionError<E>>
    where
        E: std::error::Error + From<A::Error> + 'static,
    {
        checkpoint().map_err(ResolutionAdmissionError::Stopped)?;
        let frame = memory
            .reserve(size_of::<Self>() as u64)
            .map_err(E::from)
            .map_err(ResolutionAdmissionError::Stopped)?;
        let scratch = memory
            .reserve(
                (size_of::<Vec<usize>>()
                    + size_of::<Vec<ClaimId>>()
                    + size_of::<[MemoryReservation<'memory, 'resources, A>; 2]>())
                    as u64,
            )
            .map_err(E::from)
            .map_err(ResolutionAdmissionError::Stopped)?;
        let mut chosen_guard = memory.empty_reservation();
        let outcome = if let Some(chosen) = chosen {
            let bytes = memory
                .checked_product(chosen.len() as u64, size_of::<ClaimId>() as u64)
                .map_err(E::from)
                .map_err(ResolutionAdmissionError::Stopped)?;
            chosen_guard
                .grow(bytes)
                .map_err(E::from)
                .map_err(ResolutionAdmissionError::Stopped)?;
            let mut retained = Vec::new();
            retained
                .try_reserve_exact(chosen.len())
                .map_err(ResolutionAdmissionError::Allocation)?;
            for &claim in chosen {
                checkpoint().map_err(ResolutionAdmissionError::Stopped)?;
                retained.push(claim);
            }
            ConflictOutcome::Chosen { claims: retained }
        } else {
            ConflictOutcome::Unresolved
        };
        let chosen = match &outcome {
            ConflictOutcome::Chosen { claims } => claims.as_slice(),
            ConflictOutcome::Unresolved => &[],
        };
        let [declarations, evidence, definitions] = source_counts;
        let source_count =
            super::super::checked_entry_count::checked_add(declarations, evidence, memory)?;
        let source_count =
            super::super::checked_entry_count::checked_add(source_count, definitions, memory)?;
        let source_count = if chosen.is_empty() {
            source_count
        } else {
            super::super::checked_entry_count::checked_increment(source_count, memory)?
        };
        let (cursor_guard, mut cursors) =
            ordered_identity_merge::cursors(source_count, memory, checkpoint)?;
        let lookup = |index, cursor| {
            if !chosen.is_empty() && index == source_count - 1 {
                chosen.get(cursor).copied()
            } else {
                value_at(index, cursor)
            }
        };
        let (claims_guard, claims) =
            ordered_identity_merge::collect(&mut cursors, &lookup, memory, checkpoint)?;
        drop(cursors);
        drop(cursor_guard);
        drop(scratch);
        Ok(Self {
            outcome,
            claims,
            _chosen: chosen_guard,
            _claims: claims_guard,
            _frame: frame,
        })
    }

    pub(in crate::arbitration) fn outcome(&self) -> &ConflictOutcome {
        &self.outcome
    }
    pub(in crate::arbitration) fn claims(&self) -> &[ClaimId] {
        &self.claims
    }
    pub(in crate::arbitration) fn wire_claims(&self) -> &Vec<ClaimId> {
        &self.claims
    }
}

#[cfg(test)]
mod tests {
    use precision_resource_bounds::{ResourceBoundError, ResourceBounds, ScopedMemory};

    use super::{ResolutionAdmissionError, ScopedConstraintParticipants};
    use crate::ClaimId;

    #[derive(Debug, thiserror::Error)]
    enum Stop {
        #[error("resource refusal")]
        Resource(#[from] ResourceBoundError),
        #[error("checkpoint stopped")]
        Checkpoint,
    }

    #[test]
    fn participants_merge_sources_and_preserve_every_original_stop() {
        let first = ClaimId::from_digest([1; 32]);
        let second = ClaimId::from_digest([2; 32]);
        let third = ClaimId::from_digest([3; 32]);
        let sources = [&[first, third][..], &[second, third][..]];
        let chosen = [second];
        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let sibling = memory.reserve(size_of::<u64>() as u64).unwrap();
        let mut checks = 0;
        let participants = ScopedConstraintParticipants::collect(
            Some(&chosen),
            [sources.len(), 0, 0],
            &|index, cursor| sources[index].get(cursor).copied(),
            &memory,
            &mut || {
                checks += 1;
                Ok::<_, Stop>(())
            },
        )
        .unwrap();
        assert_eq!(participants.claims(), &[first, second, third]);
        assert!(
            matches!(participants.outcome(), crate::ConflictOutcome::Chosen { claims } if claims.as_slice() == chosen)
        );
        drop(participants);
        for stop_at in 1..=checks {
            let mut reached = 0;
            let stopped = ScopedConstraintParticipants::collect(
                Some(&chosen),
                [sources.len(), 0, 0],
                &|index, cursor| sources[index].get(cursor).copied(),
                &memory,
                &mut || {
                    reached += 1;
                    if reached == stop_at {
                        Err(Stop::Checkpoint)
                    } else {
                        Ok(())
                    }
                },
            );
            assert!(matches!(
                stopped,
                Err(ResolutionAdmissionError::Stopped(Stop::Checkpoint))
            ));
            assert_eq!(memory.retained_bytes(), size_of::<u64>() as u64);
        }
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
    }
}
