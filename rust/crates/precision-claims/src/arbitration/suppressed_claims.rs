use precision_resource_bounds::{MemoryReservation, ResourceAdmission};

use crate::ClaimId;

/// Suppressed claim identities retained under their original workspace admission.
pub(super) struct SuppressedClaims<'memory, 'resources, A: ResourceAdmission + ?Sized> {
    pub(super) identities: Vec<ClaimId>,
    pub(super) _reservation: MemoryReservation<'memory, 'resources, A>,
    pub(super) _frame: MemoryReservation<'memory, 'resources, A>,
}

impl<A: ResourceAdmission + ?Sized> SuppressedClaims<'_, '_, A> {
    /// Checks the sorted identities without hiding comparisons from the caller.
    #[expect(
        clippy::indexing_slicing,
        reason = "the middle of a search lies below the length of what it searches"
    )]
    pub(super) fn contains<E>(
        &self,
        identity: ClaimId,
        checkpoint: &mut impl FnMut() -> Result<(), E>,
    ) -> Result<bool, E> {
        checkpoint()?;
        let mut low = 0;
        let mut high = self.identities.len();
        while low < high {
            checkpoint()?;
            let middle = low + (high - low) / 2;
            match self.identities[middle].cmp(&identity) {
                std::cmp::Ordering::Less => low = middle + 1,
                std::cmp::Ordering::Greater => high = middle,
                std::cmp::Ordering::Equal => return Ok(true),
            }
        }
        Ok(false)
    }
}
