use std::cell::{Cell, RefCell};

use precision_resource_bounds::{
    ResourceAdmission, ResourceBound, ResourceBoundError, ResourceBounds,
};

/// Original admission with exact successful workspace reservation observations.
#[derive(Debug, bon::Builder)]
#[builder(start_fn(vis = ""), builder_type(vis = ""))]
pub(super) struct RecordingAdmission<'bounds> {
    bounds: &'bounds ResourceBounds,
    #[builder(default)]
    peak: Cell<u64>,
    #[builder(default)]
    reservations: RefCell<Vec<(u64, u64)>>,
    #[builder(default)]
    refused_reservation: Cell<Option<(u64, u64)>>,
    #[builder(default)]
    source_reservations: RefCell<Vec<(u64, u64)>>,
    #[builder(default)]
    source_refusal: Cell<Option<(u64, u64)>>,
    #[builder(default)]
    trace_first_refusal: bool,
    #[builder(default)]
    peak_trace: RefCell<Option<(u64, u64, std::backtrace::Backtrace)>>,
}

#[allow(
    dead_code,
    reason = "each test target that includes this support calls its own part of it"
)]
impl<'bounds> RecordingAdmission<'bounds> {
    pub(super) fn new(bounds: &'bounds ResourceBounds) -> Self {
        Self::builder().bounds(bounds).build()
    }

    pub(super) fn tracing(bounds: &'bounds ResourceBounds) -> Self {
        Self::builder()
            .bounds(bounds)
            .trace_first_refusal(true)
            .build()
    }

    pub(super) fn peak(&self) -> u64 {
        self.peak.get()
    }

    pub(super) fn measure<T>(&self, operation: impl FnOnce() -> T) -> (T, u64) {
        let first = self.reservations.borrow().len();
        let result = operation();
        let peak = self.reservations.borrow()[first..]
            .iter()
            .map(|(retained, added)| retained + added)
            .max()
            .unwrap_or_default();
        (result, peak)
    }

    pub(super) fn report_peak(&self) {
        if let Some((current, additional, trace)) = self.peak_trace.borrow().as_ref() {
            eprintln!("diagnostic storage peak at {current} + {additional}:\n{trace}");
        }
    }

    pub(super) fn refused_reservation(&self) -> Option<(u64, u64)> {
        self.refused_reservation.get()
    }

    pub(super) fn reserved(&self, bytes: u64) -> bool {
        self.retained_before(bytes).is_some()
    }

    pub(super) fn retained_before(&self, bytes: u64) -> Option<u64> {
        self.reservations
            .borrow()
            .iter()
            .find_map(|(current, added)| (*added == bytes).then_some(*current))
    }

    pub(super) fn retained_before_source(&self, bytes: u64) -> Option<u64> {
        self.source_reservations
            .borrow()
            .iter()
            .find_map(|(current, added)| (*added == bytes).then_some(*current))
    }

    pub(super) fn refuse_source_reservation(&self, current: u64, additional: u64) {
        self.source_refusal.set(Some((current, additional)));
    }

    pub(super) fn reserved_over(&self, bytes: u64, retained: u64) -> bool {
        self.reservations
            .borrow()
            .iter()
            .any(|(current, added)| *added == bytes && *current >= retained)
    }

    pub(super) fn maximum_retained_before(&self, bytes: u64) -> Option<u64> {
        self.reservations
            .borrow()
            .iter()
            .filter_map(|(current, added)| (*added == bytes).then_some(*current))
            .max()
    }
}

impl ResourceAdmission for RecordingAdmission<'_> {
    type Error = ResourceBoundError;
    type Registration = ();

    fn local_source_checkpoint(&self) -> Option<Result<(), Self::Error>> {
        ResourceAdmission::local_source_checkpoint(self.bounds)
    }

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
        registration: &mut (),
    ) -> Result<(), Self::Error> {
        if self.source_refusal.get() == Some((current, additional)) {
            let attempted =
                self.bounds
                    .checked_total(ResourceBound::PassMemory, current, additional)?;
            self.refused_reservation.set(Some((current, additional)));
            return Err(ResourceBoundError::LimitReached {
                bound: ResourceBound::PassMemory,
                limit: attempted - 1,
                attempted,
            });
        }
        self.admit_live_memory(current, additional, registration)?;
        self.source_reservations
            .borrow_mut()
            .push((current, additional));
        Ok(())
    }

    fn resource_refusal(&self, cause: ResourceBoundError) -> Self::Error {
        self.bounds.resource_refusal(cause)
    }

    fn check(&self, bound: ResourceBound, attempted: u64) -> Result<(), Self::Error> {
        self.bounds.check(bound, attempted)
    }

    fn checked_total(
        &self,
        bound: ResourceBound,
        current: u64,
        additional: u64,
    ) -> Result<u64, Self::Error> {
        let total = match self.bounds.checked_total(bound, current, additional) {
            Ok(total) => total,
            Err(source) => {
                if bound == ResourceBound::PassMemory {
                    let prior = self
                        .refused_reservation
                        .replace(Some((current, additional)));
                    if self.trace_first_refusal && prior.is_none() {
                        eprintln!(
                            "first bounded storage refusal at {current} + {additional}:\n{}",
                            std::backtrace::Backtrace::force_capture()
                        );
                    }
                }
                return Err(source);
            }
        };
        if bound == ResourceBound::PassMemory {
            if self.trace_first_refusal && total > self.peak.get() {
                *self.peak_trace.borrow_mut() = Some((
                    current,
                    additional,
                    std::backtrace::Backtrace::force_capture(),
                ));
            }
            self.peak.set(self.peak.get().max(total));
            self.reservations.borrow_mut().push((current, additional));
        }
        Ok(total)
    }
}

#[test]
fn observations_keep_exact_reservation_operands_and_the_original_resource_refusal() {
    let bounds = ResourceBounds::builder().pass_memory_bytes(8).build();
    let admission = RecordingAdmission::new(&bounds);
    assert_eq!(
        admission.checked_total(ResourceBound::PassMemory, 0, 4),
        Ok(4)
    );
    assert_eq!(
        admission.measure(|| admission.checked_total(ResourceBound::PassMemory, 4, 4)),
        (Ok(8), 8)
    );
    assert_eq!(admission.peak(), 8);
    assert!(admission.reserved(4));
    assert!(admission.reserved_over(4, 4));
    assert_eq!(admission.retained_before(4), Some(0));
    assert_eq!(admission.maximum_retained_before(4), Some(4));
    assert_eq!(admission.maximum_retained_before(3), None);
    assert_eq!(admission.retained_before_source(4), None);
    let expected = ResourceBoundError::LimitReached {
        bound: ResourceBound::PassMemory,
        limit: 8,
        attempted: 9,
    };
    assert_eq!(admission.check(ResourceBound::PassMemory, 9), Err(expected));
    assert_eq!(admission.resource_refusal(expected), expected);
    assert_eq!(
        admission.checked_total(ResourceBound::PassMemory, 4, 5),
        Err(expected)
    );
    assert_eq!(admission.refused_reservation(), Some((4, 5)));
    assert_eq!(admission.peak(), 8);
    assert!(!admission.reserved(5));
}
