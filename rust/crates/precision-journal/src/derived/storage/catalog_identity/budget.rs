//! Keep provider-specific admission failures out of catalogue revisions.

use std::cell::RefCell;

use precision_resource_bounds::{
    DelegatedMemory, DiagnosticContinuation, DiagnosticReservations, MemoryReservation,
    ResourceAdmission, ResourceBound, ResourceBoundError, ResourceBounds, ScopedMemory,
};

use crate::DerivedError;

mod census_charges;
pub(crate) use census_charges::CensusCharges;

#[cfg(test)]
mod tests;

/// The ordinary census uses zero-sized child registrations, including under
/// a cumulative caller. Only distinct source accounts need per-guard storage.
pub(crate) struct CensusBudget<
    'memory,
    'resources,
    A: ResourceAdmission + ?Sized,
    C = MemoryReservation<'memory, 'resources, A>,
> {
    bounds: &'memory ResourceBounds,
    parent: &'memory ScopedMemory<'resources, A>,
    charges: RefCell<C>,
}

impl<'memory, 'resources, A: ResourceAdmission + ?Sized> CensusBudget<'memory, 'resources, A> {
    pub(crate) fn new(
        bounds: &'memory ResourceBounds,
        parent: &'memory ScopedMemory<'resources, A>,
    ) -> Self {
        debug_assert!(parent.admission().shares_live_and_source_admission());
        Self {
            bounds,
            parent,
            charges: RefCell::new(parent.empty_reservation()),
        }
    }

    pub(crate) fn independent(
        bounds: &'memory ResourceBounds,
        parent: &'memory ScopedMemory<'resources, A>,
    ) -> CensusBudget<'memory, 'resources, A, DelegatedMemory<'memory, 'resources, A>> {
        CensusBudget {
            bounds,
            parent,
            charges: RefCell::new(DelegatedMemory::new(parent)),
        }
    }
}

impl<'memory, 'resources, A: ResourceAdmission + ?Sized, C: CensusCharges<A>>
    CensusBudget<'memory, 'resources, A, C>
{
    pub(super) const fn parent(&self) -> &'memory ScopedMemory<'resources, A> {
        self.parent
    }

    pub(super) fn retain(&self, live: u64) {
        self.charges.borrow_mut().retain(live);
    }
}

/// Only a refusal of the journal's intrinsic limit may become part of the revision.
/// A caller holding other live memory must stop this read, with the original cause.
fn caller_refusal(cause: impl Into<DerivedError>) -> DerivedError {
    match cause.into() {
        DerivedError::Bound(bound) => DerivedError::CensusAdmission(bound),
        other => other,
    }
}

impl<A, C: CensusCharges<A>> ResourceAdmission for CensusBudget<'_, '_, A, C>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    type Error = DerivedError;
    type Registration = C::Registration;

    fn resource_refusal(&self, cause: ResourceBoundError) -> Self::Error {
        cause.into()
    }

    fn check(&self, bound: ResourceBound, attempted: u64) -> Result<(), Self::Error> {
        self.bounds.check(bound, attempted)?;
        if bound != ResourceBound::PassMemory {
            self.parent
                .admission()
                .check(bound, attempted)
                .map_err(caller_refusal)?;
        }
        Ok(())
    }

    fn check_pass_memory_extent(&self, extent: u64) -> Option<Result<(), Self::Error>> {
        Some(
            self.bounds
                .check(ResourceBound::PassMemory, extent)
                .map_err(DerivedError::from)
                .and_then(|()| {
                    self.parent
                        .admission()
                        .check_pass_memory_extent(extent)
                        .unwrap_or(Ok(()))
                        .map_err(caller_refusal)
                }),
        )
    }

    fn checked_total(
        &self,
        bound: ResourceBound,
        current: u64,
        additional: u64,
    ) -> Result<u64, Self::Error> {
        // The size of an independent provider's registration is not part
        // of a stored row. A refusal here must stop that caller's read.
        let result = self.bounds.checked_total(bound, current, additional);
        let total = if bound == ResourceBound::PassMemory && size_of::<C::Registration>() != 0 {
            result.map_err(caller_refusal)?
        } else {
            result?
        };
        if bound != ResourceBound::PassMemory {
            self.parent
                .admission()
                .check(bound, total)
                .map_err(caller_refusal)?;
        }
        Ok(total)
    }

    fn admit_live_memory(
        &self,
        current: u64,
        additional: u64,
        registration: &mut Self::Registration,
    ) -> Result<(), Self::Error> {
        let total = self.checked_total(ResourceBound::PassMemory, current, additional)?;
        self.charges
            .borrow_mut()
            .admit(total, additional, registration, false)
            .map_err(caller_refusal)
    }

    fn admit_source_scratch(
        &self,
        current: u64,
        additional: u64,
        registration: &mut Self::Registration,
    ) -> Result<(), Self::Error> {
        let total = self.checked_total(ResourceBound::PassMemory, current, additional)?;
        self.charges
            .borrow_mut()
            .admit(total, additional, registration, true)
            .map_err(caller_refusal)
    }

    fn shares_live_and_source_admission(&self) -> bool {
        C::SHARED
    }

    fn local_source_checkpoint(&self) -> Option<Result<(), Self::Error>> {
        self.parent
            .admission()
            .local_source_checkpoint()
            .map(|result| result.map_err(caller_refusal))
    }

    fn prepare_diagnostic_retention(
        &self,
        reservations: DiagnosticReservations<'_, '_>,
        resume: &mut DiagnosticContinuation<'_>,
    ) -> Result<(), Self::Error> {
        self.parent
            .admission()
            .prepare_diagnostic_retention(reservations, resume)
            .map_err(caller_refusal)
    }
}
