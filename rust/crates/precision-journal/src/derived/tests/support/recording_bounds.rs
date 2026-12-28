use precision_resource_bounds::{
    DiagnosticContinuation, DiagnosticReservations, ResourceAdmission, ResourceBound,
    ResourceBoundError, ResourceBounds,
};

/// Records the pass memory that an operation takes under plain `ResourceBounds`.
///
/// It answers each question as `ResourceBounds` does, so the operation takes the same path and the same memory.
/// `RecordingAdmission` registers its live memory instead, which takes another path.
#[derive(Debug, Default)]
pub(crate) struct RecordingBounds {
    bounds: ResourceBounds,
    /// Highest pass-memory figure asked for.
    pub(crate) peak: std::cell::Cell<u64>,
}

impl RecordingBounds {
    fn record(&self, bound: ResourceBound, figure: u64) {
        if bound == ResourceBound::PassMemory {
            self.peak.set(self.peak.get().max(figure));
        }
    }
}

impl ResourceAdmission for RecordingBounds {
    type Error = ResourceBoundError;
    type Registration = ();

    fn resource_refusal(&self, cause: ResourceBoundError) -> Self::Error {
        cause
    }

    fn check(&self, bound: ResourceBound, attempted: u64) -> Result<(), Self::Error> {
        self.record(bound, attempted);
        self.bounds.check(bound, attempted)
    }

    fn check_pass_memory_extent(&self, extent: u64) -> Option<Result<(), Self::Error>> {
        self.bounds.check_pass_memory_extent(extent)
    }

    fn checked_total(
        &self,
        bound: ResourceBound,
        current: u64,
        additional: u64,
    ) -> Result<u64, Self::Error> {
        let total = self.bounds.checked_total(bound, current, additional)?;
        self.record(bound, total);
        Ok(total)
    }

    fn live_memory_admission_is_passive(&self) -> bool {
        self.bounds.live_memory_admission_is_passive()
    }

    fn admit_source_scratch(
        &self,
        current: u64,
        additional: u64,
        registration: &mut (),
    ) -> Result<(), Self::Error> {
        self.admit_live_memory(current, additional, registration)
    }

    fn shares_live_and_source_admission(&self) -> bool {
        self.bounds.shares_live_and_source_admission()
    }

    fn local_source_checkpoint(&self) -> Option<Result<(), Self::Error>> {
        self.bounds.local_source_checkpoint()
    }

    fn local_source_checkpoint_is_inert(&self) -> bool {
        self.bounds.local_source_checkpoint_is_inert()
    }

    fn prepare_diagnostic_retention(
        &self,
        reservations: DiagnosticReservations<'_, '_>,
        resume: &mut DiagnosticContinuation<'_>,
    ) -> Result<(), Self::Error> {
        self.bounds
            .prepare_diagnostic_retention(reservations, resume)
    }
}
