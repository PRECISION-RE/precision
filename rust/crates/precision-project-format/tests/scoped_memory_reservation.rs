//! Scratch reservations keep exact accounting, release on normal return and unwind, and never trust a foreign total.

use std::panic::{AssertUnwindSafe, catch_unwind};

use precision_resource_bounds::ScopedMemory;
use precision_resource_bounds::{
    ResourceAdmission, ResourceBound, ResourceBoundError, ResourceBounds,
};

/// A public admission implementation whose accounting answers are arbitrary.
#[derive(Debug)]
struct ForeignTotal {
    total: u64,
}

impl ResourceAdmission for ForeignTotal {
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

    fn check(&self, _bound: ResourceBound, _attempted: u64) -> Result<(), Self::Error> {
        Ok(())
    }

    fn checked_total(
        &self,
        _bound: ResourceBound,
        _current: u64,
        _additional: u64,
    ) -> Result<u64, Self::Error> {
        Ok(self.total)
    }
}

#[test]
fn a_dropped_reservation_releases_exactly_its_bytes() {
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let first = memory.reserve(10).unwrap();
    let second = memory.reserve(20).unwrap();
    assert_eq!(memory.retained_bytes(), 30);
    drop(first);
    assert_eq!(memory.retained_bytes(), 20);
    drop(second);
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn a_reservation_released_by_unwind_leaves_no_scratch_behind() {
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let caught = catch_unwind(AssertUnwindSafe(|| {
        let _reservation = memory.reserve(64).unwrap();
        assert_eq!(memory.retained_bytes(), 64);
        panic!("unwind through a live reservation");
    }));
    assert!(caught.is_err());
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn a_refused_reservation_retains_nothing() {
    let bounds = ResourceBounds::builder().pass_memory_bytes(8).build();
    let memory = ScopedMemory::new(&bounds);
    assert!(memory.reserve(9).is_err());
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn a_foreign_total_cannot_make_a_reservation_release_more_than_it_reserved() {
    let admission = ForeignTotal { total: 0 };
    let memory = ScopedMemory::new(&admission);
    let reservation = memory.reserve(10).unwrap();
    assert_eq!(memory.retained_bytes(), 10);
    drop(reservation);
    assert_eq!(memory.retained_bytes(), 0);
}
