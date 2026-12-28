use precision_resource_bounds::{
    DelegatedMemory, MemoryReservation, ResourceAdmission, ScopedMemoryRegistration,
};

/// Pooled readers keep one provider grant for the census. When a provider
/// distinguishes sources, each child guard must hold its own original grant.
pub(crate) trait CensusCharges<A: ResourceAdmission + ?Sized> {
    type Registration: ScopedMemoryRegistration;
    const SHARED: bool;

    fn retain(&mut self, live: u64);

    /// The census already checked the sum of the current debit and growth.
    fn admit(
        &mut self,
        total: u64,
        additional: u64,
        registration: &mut Self::Registration,
        source: bool,
    ) -> Result<(), A::Error>;
}

impl<A: ResourceAdmission + ?Sized> CensusCharges<A> for MemoryReservation<'_, '_, A> {
    type Registration = ();
    const SHARED: bool = true;

    fn retain(&mut self, live: u64) {
        let released = self.shrink(self.retained_bytes() - live);
        debug_assert!(released);
    }

    fn admit(&mut self, total: u64, _: u64, (): &mut (), _: bool) -> Result<(), A::Error> {
        if total > self.retained_bytes() {
            self.grow(total - self.retained_bytes())?;
        }
        Ok(())
    }
}

impl<A: ResourceAdmission + ?Sized> CensusCharges<A> for DelegatedMemory<'_, '_, A> {
    type Registration = A::Registration;
    const SHARED: bool = false;

    fn retain(&mut self, live: u64) {
        Self::retain(self, live);
    }

    fn admit(
        &mut self,
        total: u64,
        additional: u64,
        registration: &mut A::Registration,
        source: bool,
    ) -> Result<(), A::Error> {
        let current = total - additional;
        if source {
            self.admit_source_scratch(current, additional, registration)
        } else {
            self.admit_live_memory(current, additional, registration)
        }
    }
}
