use precision_resource_bounds::{MemoryReservation, ResourceAdmission, ScopedMemory};

use super::resolution_admission_error::ResolutionAdmissionError;
use crate::ClaimId;

/// Ordered support identities with their original backing reservation.
pub(super) struct ScopedSupportClaims<'memory, 'resources, A: ResourceAdmission + ?Sized> {
    claims: Vec<ClaimId>,
    _backing: MemoryReservation<'memory, 'resources, A>,
    _frame: MemoryReservation<'memory, 'resources, A>,
}

impl<'memory, 'resources, A: ResourceAdmission + ?Sized>
    ScopedSupportClaims<'memory, 'resources, A>
{
    /// Copies the exact counted identities under the caller's workspace.
    pub(super) fn copy<E>(
        count: usize,
        identities: impl IntoIterator<Item = ClaimId>,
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
            .checked_product(count as u64, size_of::<ClaimId>() as u64)
            .map_err(E::from)
            .map_err(ResolutionAdmissionError::Stopped)?;
        let backing = memory
            .reserve(bytes)
            .map_err(E::from)
            .map_err(ResolutionAdmissionError::Stopped)?;
        let mut claims = Vec::new();
        claims
            .try_reserve_exact(count)
            .map_err(ResolutionAdmissionError::Allocation)?;
        for identity in identities {
            checkpoint().map_err(ResolutionAdmissionError::Stopped)?;
            if claims.len() == count {
                let actual = super::checked_entry_count::checked_increment(count, memory)?;
                return Err(ResolutionAdmissionError::SupportClaimReplay {
                    expected: count,
                    actual,
                });
            }
            claims.push(identity);
        }
        if claims.len() != count {
            return Err(ResolutionAdmissionError::SupportClaimReplay {
                expected: count,
                actual: claims.len(),
            });
        }
        Ok(Self {
            claims,
            _backing: backing,
            _frame: frame,
        })
    }

    pub(super) fn claims(&self) -> &[ClaimId] {
        &self.claims
    }

    pub(super) fn wire_claims(&self) -> &Vec<ClaimId> {
        &self.claims
    }
}

#[cfg(test)]
mod tests {
    use precision_resource_bounds::{
        ResourceBound, ResourceBoundError, ResourceBounds, ScopedMemory,
    };

    use super::{ResolutionAdmissionError, ScopedSupportClaims};
    use crate::ClaimId;

    #[derive(Debug, thiserror::Error)]
    enum Stop {
        #[error("resource refusal")]
        Resource(#[from] ResourceBoundError),
        #[error("checkpoint stopped")]
        Checkpoint,
    }

    #[test]
    fn counted_identities_keep_siblings_and_refuse_replay_changes() {
        let identities = [ClaimId::from_digest([1; 32]), ClaimId::from_digest([2; 32])];
        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let sibling = memory.reserve(size_of::<u64>() as u64).unwrap();
        let mut checks = 0;
        let retained =
            ScopedSupportClaims::copy(identities.len(), identities, &memory, &mut || {
                checks += 1;
                Ok::<_, Stop>(())
            })
            .unwrap();
        assert_eq!(retained.claims(), identities);
        drop(retained);
        for stop_at in 1..=checks {
            let mut reached = 0;
            let stopped =
                ScopedSupportClaims::copy(identities.len(), identities, &memory, &mut || {
                    reached += 1;
                    if reached == stop_at {
                        Err(Stop::Checkpoint)
                    } else {
                        Ok(())
                    }
                });
            assert!(matches!(
                stopped,
                Err(ResolutionAdmissionError::Stopped(Stop::Checkpoint))
            ));
            assert_eq!(memory.retained_bytes(), size_of::<u64>() as u64);
        }
        let mismatch =
            ScopedSupportClaims::copy(identities.len() - 1, identities, &memory, &mut || {
                Ok::<_, Stop>(())
            });
        assert!(matches!(
            mismatch,
            Err(ResolutionAdmissionError::SupportClaimReplay {
                expected: 1,
                actual: 2
            })
        ));
        assert_eq!(memory.retained_bytes(), size_of::<u64>() as u64);
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
    }

    #[test]
    fn identities_refuse_one_below_and_progress_at_the_exact_bound() {
        let identity = ClaimId::from_digest([1; 32]);
        let sibling_bytes = size_of::<u64>() as u64;
        let exact = sibling_bytes
            + size_of::<ScopedSupportClaims<'_, '_, ResourceBounds>>() as u64
            + size_of::<ClaimId>() as u64;
        for limit in [exact - 1, exact] {
            let bounds = ResourceBounds::builder().pass_memory_bytes(limit).build();
            let memory = ScopedMemory::new(&bounds);
            let sibling = memory.reserve(sibling_bytes).unwrap();
            let retained =
                ScopedSupportClaims::copy(1, [identity], &memory, &mut || Ok::<_, Stop>(()));
            if limit < exact {
                assert!(
                    matches!(retained, Err(ResolutionAdmissionError::Stopped(Stop::Resource(
                    ResourceBoundError::LimitReached { bound: ResourceBound::PassMemory, limit: actual, attempted }
                ))) if actual == limit && attempted == exact)
                );
            } else {
                let retained = retained.unwrap();
                assert_eq!(retained.claims(), &[identity]);
                drop(retained);
            }
            assert_eq!(memory.retained_bytes(), sibling_bytes);
            drop(sibling);
        }
    }
}
