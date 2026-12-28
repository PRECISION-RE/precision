use std::cell::Cell;

use precision_resource_bounds::{ResourceAdmission, ResourceBound, ResourceBoundError};

/// Injects a whole-run stop only when source scratch overlaps the admitted fixed root values.
#[derive(Debug, bon::Builder)]
pub(super) struct SourceScratchRefusal {
    fixed_bytes: u64,
    pub(super) reached: Cell<bool>,
}

impl ResourceAdmission for SourceScratchRefusal {
    type Error = ResourceBoundError;

    type Registration = Option<precision_resource_bounds::LiveMemoryReservation>;
    fn prepare_diagnostic_retention(
        &self,
        reservations: precision_resource_bounds::DiagnosticReservations<'_, '_>,
        resume: &mut precision_resource_bounds::DiagnosticContinuation<'_>,
    ) -> Result<(), Self::Error> {
        reservations.continue_live(resume);
        Ok(())
    }

    fn admit_source_scratch(
        &self,
        current: u64,
        additional: u64,
        registration: &mut Option<precision_resource_bounds::LiveMemoryReservation>,
    ) -> Result<(), Self::Error> {
        self.admit_live_memory(current, additional, registration)
    }

    fn resource_refusal(&self, cause: ResourceBoundError) -> Self::Error {
        cause
    }

    fn check(&self, bound: ResourceBound, attempted: u64) -> Result<(), Self::Error> {
        if bound == ResourceBound::PassMemory && attempted > self.fixed_bytes {
            self.reached.set(true);
            return Err(ResourceBoundError::LimitReached {
                bound: ResourceBound::PassTimeBudget,
                limit: 0,
                attempted: 1,
            });
        }
        Ok(())
    }

    fn checked_total(
        &self,
        bound: ResourceBound,
        current: u64,
        additional: u64,
    ) -> Result<u64, Self::Error> {
        let total =
            current
                .checked_add(additional)
                .ok_or(ResourceBoundError::AccountingOverflow {
                    bound,
                    current,
                    additional,
                })?;
        self.check(bound, total)?;
        Ok(total)
    }
}
