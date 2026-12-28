use precision_resource_bounds::{MemoryReservation, ResourceAdmission, ScopedMemory};

use super::name_support::NameSupport;
use super::resolution_admission_error::ResolutionAdmissionError;
use super::scoped_text::ScopedText;
use crate::{ClaimId, SymbolName};

/// One copied name and its complete supporting claims under the original account.
pub(super) struct ScopedNameSupport<'memory, 'resources, A: ResourceAdmission + ?Sized> {
    support: NameSupport,
    text: MemoryReservation<'memory, 'resources, A>,
    claims: MemoryReservation<'memory, 'resources, A>,
    frame: MemoryReservation<'memory, 'resources, A>,
}

impl<'memory, 'resources, A: ResourceAdmission + ?Sized> ScopedNameSupport<'memory, 'resources, A> {
    /// Copies one canonical name and its ordered claim identities.
    pub(super) fn copy<E>(
        name: &SymbolName,
        identities: &[ClaimId],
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
            .checked_product(identities.len() as u64, size_of::<ClaimId>() as u64)
            .map_err(E::from)
            .map_err(ResolutionAdmissionError::Stopped)?;
        let claims = memory
            .reserve(bytes)
            .map_err(E::from)
            .map_err(ResolutionAdmissionError::Stopped)?;
        let mut copied = Vec::new();
        copied
            .try_reserve_exact(identities.len())
            .map_err(ResolutionAdmissionError::Allocation)?;
        for identity in identities {
            checkpoint().map_err(ResolutionAdmissionError::Stopped)?;
            copied.push(*identity);
        }
        let text = ScopedText::copy(name, memory, checkpoint)?;
        let (name, text, text_frame) = text.into_parts();
        let support = NameSupport::builder().name(name).claims(copied).build();
        drop(text_frame);
        Ok(Self {
            support,
            text,
            claims,
            frame,
        })
    }

    /// Moves support and every live guard to an admitted destination.
    pub(super) fn into_parts(
        self,
    ) -> (
        NameSupport,
        MemoryReservation<'memory, 'resources, A>,
        MemoryReservation<'memory, 'resources, A>,
        MemoryReservation<'memory, 'resources, A>,
    ) {
        (self.support, self.text, self.claims, self.frame)
    }
}

#[cfg(test)]
mod tests {
    use super::ScopedNameSupport;
    use crate::{ClaimId, SymbolName};
    use precision_resource_bounds::{ResourceBoundError, ResourceBounds, ScopedMemory};

    #[derive(Debug, thiserror::Error)]
    enum Stop {
        #[error("resource refusal")]
        Resource(#[from] ResourceBoundError),
        #[error("checkpoint stopped")]
        Checkpoint,
    }

    #[test]
    fn support_keeps_text_claims_and_sibling_through_stops() {
        let name = SymbolName::new("résultat").unwrap();
        let identities = [ClaimId::from_digest([1; 32]), ClaimId::from_digest([2; 32])];
        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let sibling = memory.reserve(size_of::<u64>() as u64).unwrap();
        let mut checks = 0;
        let copied = ScopedNameSupport::copy(&name, &identities, &memory, &mut || {
            checks += 1;
            Ok::<_, Stop>(())
        })
        .unwrap();
        let (support, text, claims, frame) = copied.into_parts();
        assert_eq!(support.name(), &name);
        assert_eq!(support.claims(), identities);
        drop(support);
        drop(text);
        drop(claims);
        drop(frame);
        for stop_at in 1..=checks {
            let mut reached = 0;
            let stopped = ScopedNameSupport::copy(&name, &identities, &memory, &mut || {
                reached += 1;
                if reached == stop_at {
                    Err(Stop::Checkpoint)
                } else {
                    Ok(())
                }
            });
            assert!(matches!(
                stopped,
                Err(super::ResolutionAdmissionError::Stopped(Stop::Checkpoint))
            ));
            assert_eq!(memory.retained_bytes(), size_of::<u64>() as u64);
        }
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
    }
}
