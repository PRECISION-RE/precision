use precision_resource_bounds::{
    LiveMemoryReservation, ResourceAdmission, ResourceBound, ResourceBoundError, ResourceRunError,
};

use super::PassContext;

impl ResourceAdmission for PassContext {
    type Error = ResourceRunError;

    type Registration = Option<precision_resource_bounds::LiveMemoryReservation>;
    fn resource_refusal(&self, cause: ResourceBoundError) -> Self::Error {
        self.resources().resource_refusal(cause)
    }

    fn check(&self, bound: ResourceBound, attempted: u64) -> Result<(), Self::Error> {
        if bound == ResourceBound::PassMemory {
            self.check_memory_overlap(attempted)
        } else {
            self.resources().check(bound, attempted)
        }
    }

    fn checked_total(
        &self,
        bound: ResourceBound,
        current: u64,
        additional: u64,
    ) -> Result<u64, Self::Error> {
        let total = current.checked_add(additional).ok_or_else(|| {
            self.resource_refusal(ResourceBoundError::AccountingOverflow {
                bound,
                current,
                additional,
            })
        })?;
        self.check(bound, total)?;
        Ok(total)
    }

    fn admit_live_memory(
        &self,
        _current: u64,
        additional: u64,
        registration: &mut Option<LiveMemoryReservation>,
    ) -> Result<(), Self::Error> {
        if let Some(registration) = registration {
            self.resources()
                .grow_live_memory(self.memory_usage(), registration, additional)
        } else {
            *registration = Some(
                self.resources()
                    .reserve_live_memory(self.memory_usage(), additional)?,
            );
            Ok(())
        }
    }

    fn admit_source_scratch(
        &self,
        current: u64,
        additional: u64,
        registration: &mut Option<LiveMemoryReservation>,
    ) -> Result<(), Self::Error> {
        self.admit_live_memory(current, additional, registration)
    }

    fn shares_live_and_source_admission(&self) -> bool {
        true
    }

    fn local_source_checkpoint(&self) -> Option<Result<(), Self::Error>> {
        Some(
            self.memory_usage()
                .validate_composite_execution(self.resources(), None, None),
        )
    }

    fn prepare_diagnostic_retention(
        &self,
        reservations: precision_resource_bounds::DiagnosticReservations<'_, '_>,
        resume: &mut precision_resource_bounds::DiagnosticContinuation<'_>,
    ) -> Result<(), Self::Error> {
        self.resources().prepare_registered_diagnostic_retention(
            self.memory_usage(),
            None,
            None,
            reservations,
            resume,
        )
    }

    fn adopt_live_memory(
        &self,
        registration: &mut Option<LiveMemoryReservation>,
    ) -> Result<bool, Self::Error> {
        let Some(registration) = registration else {
            return Ok(false);
        };
        self.resources()
            .adopt_live_memory(self.memory_usage(), registration)?;
        Ok(true)
    }
}
