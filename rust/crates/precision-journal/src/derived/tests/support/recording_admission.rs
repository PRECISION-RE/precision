use precision_resource_bounds::{
    ResourceAdmission, ResourceBound, ResourceBoundError, ResourceBounds,
};

/// Actual accepted and attempted pass-memory figures of a bounded source operation.
#[derive(Debug)]
pub(crate) struct RecordingAdmission {
    /// Original configured resource bounds.
    pub(crate) bounds: ResourceBounds,
    /// Highest observed pass-memory admission figure.
    pub(crate) peak: std::cell::Cell<u64>,
}

impl ResourceAdmission for RecordingAdmission {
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
        registration: &mut Self::Registration,
    ) -> Result<(), Self::Error> {
        self.admit_live_memory(current, additional, registration)
    }

    fn resource_refusal(&self, cause: Self::Error) -> Self::Error {
        cause
    }

    fn check(&self, bound: ResourceBound, attempted: u64) -> Result<(), Self::Error> {
        if bound == ResourceBound::PassMemory {
            self.peak.set(self.peak.get().max(attempted));
        }
        self.bounds.check(bound, attempted)
    }

    fn checked_total(
        &self,
        bound: ResourceBound,
        current: u64,
        additional: u64,
    ) -> Result<u64, Self::Error> {
        let total = self.bounds.checked_total(bound, current, additional)?;
        if bound == ResourceBound::PassMemory {
            self.peak.set(self.peak.get().max(total));
        }
        Ok(total)
    }
}
