use precision_resource_bounds::{MemoryReservation, ResourceAdmission, ScopedMemory};

use super::claim_standings::ClaimStandings;
use super::resolution_admission_error::ResolutionAdmissionError;
use crate::{ClaimId, ClaimStanding};

/// Ordered standings and their original-account workspace reservations.
pub(super) struct ScopedClaimStandings<'memory, 'resources, A: ResourceAdmission + ?Sized> {
    standings: ClaimStandings,
    memory: &'memory ScopedMemory<'resources, A>,
    reservation: MemoryReservation<'memory, 'resources, A>,
    frame: MemoryReservation<'memory, 'resources, A>,
}

impl<'memory, 'resources, A: ResourceAdmission + ?Sized>
    ScopedClaimStandings<'memory, 'resources, A>
{
    /// Admits the known initial capacity before constructing its backing storage.
    pub(super) fn new<E>(
        capacity: usize,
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
        let bytes = memory
            .checked_product(
                capacity as u64,
                size_of::<(ClaimId, ClaimStanding)>() as u64,
            )
            .map_err(E::from)
            .map_err(ResolutionAdmissionError::Stopped)?;
        let reservation = memory
            .reserve(bytes)
            .map_err(E::from)
            .map_err(ResolutionAdmissionError::Stopped)?;
        let mut entries = Vec::new();
        entries
            .try_reserve_exact(capacity)
            .map_err(ResolutionAdmissionError::Allocation)?;
        Ok(Self {
            standings: ClaimStandings { entries },
            memory,
            reservation,
            frame,
        })
    }

    /// Inserts or replaces a standing; a stop abandons the complete local owner.
    #[expect(
        clippy::indexing_slicing,
        reason = "the middle of a search lies below the length of what it searches"
    )]
    pub(super) fn insert<E>(
        mut self,
        identity: ClaimId,
        standing: ClaimStanding,
        checkpoint: &mut impl FnMut() -> Result<(), E>,
    ) -> Result<Self, ResolutionAdmissionError<E>>
    where
        E: std::error::Error + From<A::Error> + 'static,
    {
        checkpoint().map_err(ResolutionAdmissionError::Stopped)?;
        let mut low = 0;
        let mut high = self.standings.entries.len();
        while low < high {
            checkpoint().map_err(ResolutionAdmissionError::Stopped)?;
            let middle = low + (high - low) / 2;
            match self.standings.entries[middle].0.cmp(&identity) {
                std::cmp::Ordering::Less => low = middle + 1,
                std::cmp::Ordering::Greater => high = middle,
                std::cmp::Ordering::Equal => {
                    self.standings.entries[middle].1 = standing;
                    return Ok(self);
                }
            }
        }
        let current = self.standings.entries.len() as u64;
        let next_count = current.checked_add(1).ok_or_else(|| {
            ResolutionAdmissionError::Stopped(E::from(self.memory.refuse(
                precision_resource_bounds::ResourceBoundError::AccountingOverflow {
                    bound: precision_resource_bounds::ResourceBound::EntryCount,
                    current,
                    additional: 1,
                },
            )))
        })?;
        self.memory
            .admit_entries(next_count)
            .map_err(E::from)
            .map_err(ResolutionAdmissionError::Stopped)?;
        let new_count = usize::try_from(next_count).map_err(|_| {
            ResolutionAdmissionError::Stopped(E::from(self.memory.refuse(
                precision_resource_bounds::ResourceBoundError::RepresentationOverflow {
                    bound: precision_resource_bounds::ResourceBound::EntryCount,
                    value: next_count,
                    maximum: usize::MAX as u64,
                },
            )))
        })?;
        if self.standings.entries.len() == self.standings.entries.capacity() {
            let bytes = self
                .memory
                .checked_product(
                    new_count as u64,
                    size_of::<(ClaimId, ClaimStanding)>() as u64,
                )
                .map_err(E::from)
                .map_err(ResolutionAdmissionError::Stopped)?;
            let next_reservation = self
                .memory
                .reserve(bytes)
                .map_err(E::from)
                .map_err(ResolutionAdmissionError::Stopped)?;
            let mut next = Vec::new();
            next.try_reserve_exact(new_count)
                .map_err(ResolutionAdmissionError::Allocation)?;
            for entry in &self.standings.entries {
                checkpoint().map_err(ResolutionAdmissionError::Stopped)?;
                next.push(*entry);
            }
            self.standings.entries = next;
            self.reservation = next_reservation;
        }
        self.standings.entries.push((identity, standing));
        for index in (low..self.standings.entries.len() - 1).rev() {
            checkpoint().map_err(ResolutionAdmissionError::Stopped)?;
            self.standings.entries.swap(index, index + 1);
        }
        Ok(self)
    }

    /// The standings while their original admission remains live.
    pub(super) fn standings(&self) -> &ClaimStandings {
        &self.standings
    }

    pub(super) fn retire_inline_frame(&mut self) {
        self.frame.release_all();
    }
}

#[cfg(test)]
mod tests {
    use precision_resource_bounds::{ResourceBoundError, ResourceBounds, ScopedMemory};

    use super::ScopedClaimStandings;
    use crate::{ClaimId, ClaimStanding};

    #[derive(Debug, thiserror::Error)]
    enum Stop {
        #[error("resource refusal")]
        Resource(#[from] ResourceBoundError),
        #[error("checkpoint stopped")]
        Checkpoint,
    }

    #[test]
    fn growth_and_replacement_keep_order_and_the_live_sibling() {
        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let sibling = memory.reserve(size_of::<u64>() as u64).unwrap();
        let first = ClaimId::from_digest([1; 32]);
        let second = ClaimId::from_digest([2; 32]);
        let standings = ScopedClaimStandings::new(1, &memory, &mut || Ok::<_, Stop>(()))
            .unwrap()
            .insert(second, ClaimStanding::Tied, &mut || Ok::<_, Stop>(()))
            .unwrap()
            .insert(first, ClaimStanding::Unranked, &mut || Ok::<_, Stop>(()))
            .unwrap()
            .insert(second, ClaimStanding::Effective, &mut || Ok::<_, Stop>(()))
            .unwrap();
        assert_eq!(
            standings.standings().keys().copied().collect::<Vec<_>>(),
            [first, second]
        );
        assert_eq!(standings.standings()[&second], ClaimStanding::Effective);
        drop(standings);
        assert_eq!(memory.retained_bytes(), size_of::<u64>() as u64);
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
    }

    #[test]
    fn interrupted_replacement_transfer_releases_both_owned_buffers() {
        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let sibling_bytes = size_of::<u64>() as u64;
        let sibling = memory.reserve(sibling_bytes).unwrap();
        let standings = ScopedClaimStandings::new(1, &memory, &mut || Ok::<_, Stop>(()))
            .unwrap()
            .insert(
                ClaimId::from_digest([2; 32]),
                ClaimStanding::Tied,
                &mut || Ok::<_, Stop>(()),
            )
            .unwrap();
        let mut checks = 0;
        let stopped = standings.insert(
            ClaimId::from_digest([1; 32]),
            ClaimStanding::Effective,
            &mut || {
                checks += 1;
                if checks == 3 {
                    Err(Stop::Checkpoint)
                } else {
                    Ok(())
                }
            },
        );
        assert!(matches!(
            stopped,
            Err(super::ResolutionAdmissionError::Stopped(Stop::Checkpoint))
        ));
        assert_eq!(memory.retained_bytes(), sibling_bytes);
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
    }
}
