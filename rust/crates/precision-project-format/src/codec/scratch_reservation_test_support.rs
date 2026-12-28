use std::cell::{Cell, RefCell};

use precision_resource_bounds::{
    DetachedMemoryReservation, LiveMemoryReservation, ResourceAdmission, ResourceBound,
    ResourceBoundError, ResourceBounds, ResourceRun, ResourceRunError,
};

scoped_tls_hkt::scoped_thread_local!(static SOURCE_ADMISSION_ACTION: for<'a> &'a (dyn Fn() + 'a));

struct ActiveRegistration<'a>(&'a Cell<Option<*mut Option<LiveMemoryReservation>>>);

impl Drop for ActiveRegistration<'_> {
    fn drop(&mut self) {
        self.0.set(None);
    }
}

pub(super) fn with_source_admission_action<T>(
    action: &dyn Fn(),
    operation: impl FnOnce() -> T,
) -> T {
    SOURCE_ADMISSION_ACTION.set(action, operation)
}

/// Original producer admission observing live nested registrations.
pub(super) struct RegisteredReentryAdmission {
    run: ResourceRun,
    armed: Cell<bool>,
    outer_live: Cell<bool>,
    nested_live: Cell<bool>,
    outer_slot: Cell<Option<*mut Option<LiveMemoryReservation>>>,
    distinct_slots: Cell<bool>,
    refuse_outer: Cell<bool>,
}

impl RegisteredReentryAdmission {
    pub(super) fn new(run: ResourceRun) -> Self {
        Self {
            run,
            armed: Cell::new(false),
            outer_live: Cell::new(false),
            nested_live: Cell::new(false),
            outer_slot: Cell::new(None),
            distinct_slots: Cell::new(false),
            refuse_outer: Cell::new(false),
        }
    }

    pub(super) fn arm(&self) {
        self.armed.set(true);
    }

    pub(super) fn arm_refusal(&self) {
        self.refuse_outer.set(true);
        self.arm();
    }

    pub(super) fn observed_live_registrations(&self) -> bool {
        self.outer_live.get() && self.nested_live.get() && self.distinct_slots.get()
    }
}

impl ResourceAdmission for RegisteredReentryAdmission {
    type Error = ResourceRunError;
    type Registration = Option<precision_resource_bounds::LiveMemoryReservation>;

    fn prepare_diagnostic_retention(
        &self,
        reservations: precision_resource_bounds::DiagnosticReservations<'_, '_>,
        resume: &mut precision_resource_bounds::DiagnosticContinuation<'_>,
    ) -> Result<(), Self::Error> {
        self.run.prepare_diagnostic_retention(reservations, resume)
    }

    fn resource_refusal(&self, cause: ResourceBoundError) -> Self::Error {
        ResourceAdmission::resource_refusal(&self.run, cause)
    }

    fn check(&self, bound: ResourceBound, attempted: u64) -> Result<(), Self::Error> {
        ResourceAdmission::check(&self.run, bound, attempted)
    }

    fn checked_total(
        &self,
        bound: ResourceBound,
        current: u64,
        additional: u64,
    ) -> Result<u64, Self::Error> {
        ResourceAdmission::checked_total(&self.run, bound, current, additional)
    }

    fn admit_live_memory(
        &self,
        current: u64,
        additional: u64,
        registration: &mut Option<LiveMemoryReservation>,
    ) -> Result<(), Self::Error> {
        ResourceAdmission::admit_live_memory(&self.run, current, additional, registration)
    }

    fn admit_source_scratch(
        &self,
        current: u64,
        additional: u64,
        registration: &mut Option<LiveMemoryReservation>,
    ) -> Result<(), Self::Error> {
        ResourceAdmission::admit_source_scratch(&self.run, current, additional, registration)?;
        let slot = std::ptr::from_mut(&mut *registration);
        if self.armed.replace(false) {
            self.outer_live.set(registration.is_some());
            self.outer_slot.set(Some(slot));
            let active = ActiveRegistration(&self.outer_slot);
            SOURCE_ADMISSION_ACTION.with(|action| action());
            drop(active);
            if self.refuse_outer.replace(false) {
                return Err(ResourceAdmission::resource_refusal(
                    &self.run,
                    ResourceBoundError::LimitReached {
                        bound: ResourceBound::PassMemory,
                        limit: current,
                        attempted: current
                            .checked_add(additional)
                            .expect("fixture operands fit"),
                    },
                ));
            }
        } else if SOURCE_ADMISSION_ACTION.is_set() {
            self.nested_live.set(registration.is_some());
            self.distinct_slots
                .set(self.outer_slot.get().is_some_and(|outer| outer != slot));
        }
        Ok(())
    }
}

/// Original admission with a synchronous source scratch action.
pub(super) struct SourceReentryAdmission {
    bounds: ResourceBounds,
    sibling: RefCell<Option<DetachedMemoryReservation>>,
    armed: Cell<bool>,
    released: Cell<bool>,
    refuse: Cell<bool>,
    refuse_nested: Cell<bool>,
    active_registration: Cell<Option<*mut Option<LiveMemoryReservation>>>,
    distinct_nested_slot: Cell<bool>,
}

impl SourceReentryAdmission {
    pub(super) fn new() -> Self {
        Self {
            bounds: ResourceBounds::default(),
            sibling: RefCell::new(None),
            armed: Cell::new(false),
            released: Cell::new(false),
            refuse: Cell::new(false),
            refuse_nested: Cell::new(false),
            active_registration: Cell::new(None),
            distinct_nested_slot: Cell::new(false),
        }
    }

    pub(super) fn set_sibling(&self, sibling: DetachedMemoryReservation) {
        let previous = self.sibling.borrow_mut().replace(sibling);
        assert!(previous.is_none());
    }

    pub(super) fn arm(&self) {
        self.armed.set(true);
    }

    pub(super) fn arm_refusal(&self) {
        self.refuse.set(true);
        self.arm();
    }

    pub(super) fn arm_nested_refusal(&self) {
        self.refuse_nested.set(true);
        self.arm();
    }

    pub(super) fn released(&self) -> bool {
        self.released.get() && self.sibling.borrow().is_none()
    }

    pub(super) fn distinct_nested_slot(&self) -> bool {
        self.distinct_nested_slot.get()
    }
}

impl ResourceAdmission for SourceReentryAdmission {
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

    fn resource_refusal(&self, source: ResourceBoundError) -> Self::Error {
        source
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

    fn admit_source_scratch(
        &self,
        current: u64,
        additional: u64,
        registration: &mut Option<LiveMemoryReservation>,
    ) -> Result<(), Self::Error> {
        assert!(registration.is_none());
        let registration_address = std::ptr::from_mut(registration);
        if let Some(active) = self.active_registration.get() {
            self.distinct_nested_slot
                .set(active != registration_address);
        }
        if !self.armed.get() && self.refuse_nested.replace(false) {
            return Err(ResourceBoundError::LimitReached {
                bound: ResourceBound::PassMemory,
                limit: current,
                attempted: current
                    .checked_add(additional)
                    .expect("fixture operands fit"),
            });
        }
        if self.armed.replace(false) {
            assert!(
                self.active_registration
                    .replace(Some(registration_address))
                    .is_none()
            );
            let active = ActiveRegistration(&self.active_registration);
            if SOURCE_ADMISSION_ACTION.is_set() {
                SOURCE_ADMISSION_ACTION.with(|action| action());
            } else {
                let sibling = self.sibling.borrow_mut().take().expect("sibling is live");
                drop(sibling);
            }
            drop(active);
            self.released.set(true);
            if self.refuse.replace(false) {
                return Err(ResourceBoundError::LimitReached {
                    bound: ResourceBound::PassMemory,
                    limit: current,
                    attempted: current
                        .checked_add(additional)
                        .expect("fixture operands fit"),
                });
            }
        }
        self.checked_total(ResourceBound::PassMemory, current, additional)
            .map(|_| ())
    }
}
