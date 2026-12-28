use std::sync::atomic::Ordering;

use super::shared_memory_counter::SharedMemoryCounter;
use super::{DetachedMemoryAdoptionError, LiveMemoryReservation, ResourceAdmission, ScopedMemory};

/// Release-only ownership of bytes admitted by their original workspace.
#[derive(Debug)]
pub struct DetachedMemoryReservation {
    counter: Option<SharedMemoryCounter>,
    bytes: u64,
    pub(super) registration: Option<LiveMemoryReservation>,
}

impl DetachedMemoryReservation {
    pub(super) fn new(
        counter: Option<SharedMemoryCounter>,
        bytes: u64,
        registration: Option<LiveMemoryReservation>,
    ) -> Self {
        Self {
            counter,
            bytes,
            registration,
        }
    }

    pub(super) fn belongs_to_workspace<A: ResourceAdmission + ?Sized>(
        &self,
        memory: &ScopedMemory<'_, A>,
    ) -> bool {
        self.counter
            .as_ref()
            .is_some_and(|counter| memory.owns_counter(counter))
    }

    #[expect(
        clippy::expect_used,
        reason = "sealing follows the validation of the registration"
    )]
    pub(super) fn seal_prepared(&mut self) {
        let registration = self
            .registration
            .as_mut()
            .expect("validated diagnostic registration");
        registration.prepared_seal().seal();
        self.retire_adopted();
    }

    #[expect(
        clippy::expect_used,
        reason = "a registered diagnostic holds its workspace and its adopted bytes are part of what the counter retains"
    )]
    fn retire_adopted(&mut self) {
        let counter = self
            .counter
            .as_ref()
            .expect("registered diagnostic workspace");
        counter
            .retained()
            .try_update(Ordering::AcqRel, Ordering::Acquire, |current| {
                current.checked_sub(self.bytes)
            })
            .expect("adopted scratch exceeds retained bytes");
        self.bytes = 0;
        self.registration = None;
        self.counter = None;
    }

    /// Adopts final ownership through the workspace that issued this reservation.
    ///
    /// A false result leaves this reservation live.
    /// The caller retains its admission and result frames through this operation.
    ///
    /// # Errors
    /// A different workspace or the original admission refuses adoption.
    pub fn adopt<A: ResourceAdmission + ?Sized>(
        &mut self,
        memory: &ScopedMemory<'_, A>,
    ) -> Result<bool, DetachedMemoryAdoptionError<A::Error>> {
        let Some(counter) = &self.counter else {
            return Ok(false);
        };
        if !memory.owns_counter(counter) {
            return Err(DetachedMemoryAdoptionError::WorkspaceMismatch);
        }
        if !memory
            .admission()
            .adopt_live_memory(&mut self.registration)
            .map_err(DetachedMemoryAdoptionError::Admission)?
        {
            return Ok(false);
        }
        self.retire_adopted();
        Ok(true)
    }
}

impl Drop for DetachedMemoryReservation {
    #[expect(
        clippy::expect_used,
        reason = "the counter retains every scratch byte it issued"
    )]
    fn drop(&mut self) {
        if let Some(counter) = &self.counter {
            counter
                .retained()
                .try_update(Ordering::AcqRel, Ordering::Acquire, |current| {
                    current.checked_sub(self.bytes)
                })
                .expect("released scratch exceeds retained bytes");
        }
        drop(self.registration.take());
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use crate::{
        DetachedMemoryAdoptionError, LiveMemoryReservation, ResourceAdmission, ResourceBound,
        ResourceBoundError, ResourceBounds, ScopedMemory,
    };

    struct Admission {
        bounds: ResourceBounds,
        calls: Cell<usize>,
        adopt: bool,
    }

    impl ResourceAdmission for Admission {
        type Error = ResourceBoundError;

        type Registration = Option<LiveMemoryReservation>;
        fn prepare_diagnostic_retention(
            &self,
            reservations: crate::DiagnosticReservations<'_, '_>,
            resume: &mut crate::DiagnosticContinuation<'_>,
        ) -> Result<(), Self::Error> {
            reservations.continue_live(resume);
            Ok(())
        }

        fn admit_source_scratch(
            &self,
            current: u64,
            additional: u64,
            registration: &mut Option<LiveMemoryReservation>,
        ) -> Result<(), Self::Error> {
            self.admit_live_memory(current, additional, registration)
        }

        fn resource_refusal(&self, cause: ResourceBoundError) -> Self::Error {
            cause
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
            self.bounds.checked_total(bound, current, additional)
        }
        fn adopt_live_memory(
            &self,
            _: &mut Option<LiveMemoryReservation>,
        ) -> Result<bool, Self::Error> {
            self.calls.set(self.calls.get() + 1);
            Ok(self.adopt)
        }
    }

    #[test]
    fn final_adoption_uses_only_the_original_workspace_and_runs_once() {
        let admission = Admission {
            bounds: ResourceBounds::default(),
            calls: Cell::new(0),
            adopt: true,
        };
        let memory = ScopedMemory::new(&admission);
        let other = ScopedMemory::new(&admission);
        let sibling = memory.reserve(4).unwrap();
        let mut original = memory.reserve(3).unwrap();
        let mut detached = original.detach().unwrap();
        assert!(matches!(
            detached.adopt(&other),
            Err(DetachedMemoryAdoptionError::WorkspaceMismatch)
        ));
        assert_eq!(admission.calls.get(), 0);
        assert!(detached.adopt(&memory).unwrap());
        assert_eq!(admission.calls.get(), 1);
        assert!(!detached.adopt(&memory).unwrap());
        assert_eq!(admission.calls.get(), 1);
        drop(detached);
        drop(original);
        assert_eq!(memory.retained_bytes(), 4);
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
    }

    #[test]
    fn declined_adoption_keeps_the_live_reservation() {
        let admission = Admission {
            bounds: ResourceBounds::default(),
            calls: Cell::new(0),
            adopt: false,
        };
        let memory = ScopedMemory::new(&admission);
        let mut original = memory.reserve(3).unwrap();
        let mut detached = original.detach().unwrap();
        assert!(!detached.adopt(&memory).unwrap());
        assert_eq!(admission.calls.get(), 1);
        assert!(memory.retained_bytes() >= 3);
        drop(detached);
        drop(original);
        assert_eq!(memory.retained_bytes(), 0);
    }
}
