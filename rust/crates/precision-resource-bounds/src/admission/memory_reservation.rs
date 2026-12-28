use super::{
    DetachedMemoryReservation, LiveMemoryReservation, MemoryDetachError, ResourceAdmission,
    ScopedMemory, ScopedMemoryRegistration,
};

/// Scratch ownership released on normal return and unwind.
///
/// ```compile_fail
/// use precision_resource_bounds::{MemoryReservation, ResourceBounds, ScopedMemory};
/// let bounds = ResourceBounds::default();
/// let memory = ScopedMemory::new(&bounds);
/// let _ = MemoryReservation::builder().memory(&memory).bytes(1).build();
/// ```
#[derive(Debug, bon::Builder)]
#[builder(start_fn(vis = ""), builder_type(vis = ""))]
pub struct MemoryReservation<'memory, 'resources, A: ResourceAdmission + ?Sized> {
    memory: &'memory ScopedMemory<'resources, A>,
    bytes: u64,
    registration: A::Registration,
}

impl<'memory, 'resources, A: ResourceAdmission + ?Sized> MemoryReservation<'memory, 'resources, A> {
    /// Borrows the workspace that admitted this reservation.
    #[must_use]
    pub const fn workspace(&self) -> &'memory ScopedMemory<'resources, A> {
        self.memory
    }

    /// Bytes still owned by this reservation.
    #[must_use]
    pub const fn retained_bytes(&self) -> u64 {
        self.bytes
    }

    pub(super) fn new(
        memory: &'memory ScopedMemory<'resources, A>,
        bytes: u64,
        registration: A::Registration,
    ) -> Self {
        Self::builder()
            .memory(memory)
            .bytes(bytes)
            .registration(registration)
            .build()
    }

    pub(super) fn transfer_registration(&mut self) -> (u64, Option<LiveMemoryReservation>) {
        let bytes = std::mem::take(&mut self.bytes);
        (bytes, self.registration.slot_mut().and_then(Option::take))
    }

    /// Transfers the debit while borrowing the original workspace.
    ///
    /// A cumulative registration stays in this guard for an independent transfer.
    #[must_use]
    pub fn borrow_source_debit(
        &mut self,
    ) -> Option<precision_wire_model::ScopedSourceScratchReceipt<'memory>> {
        if self.registration.live().is_some() {
            return None;
        }
        let bytes = std::mem::take(&mut self.bytes);
        Some(self.memory.borrow_source_debit(bytes))
    }

    /// Whether this guard can transfer its debit through the workspace ledger alone.
    #[must_use]
    pub fn has_unregistered_debit(&self) -> bool {
        self.registration.live().is_none() && self.bytes != 0
    }

    /// Transfers an unregistered debit into an independent source scratch receipt.
    ///
    /// The caller admits the state, attempt, result and destination storage.
    /// An existing cumulative registration needs the ordinary detached guard.
    /// A refusal or checkpoint stop leaves the original reservation live.
    pub fn detach_source_debit_with_failure<State>(
        &mut self,
        state: &mut State,
        select: fn(&mut State, MemoryDetachError<A::Error>),
        checkpoint: fn(&mut State) -> std::ops::ControlFlow<()>,
    ) -> Option<precision_wire_model::SourceScratchReceipt> {
        if !self.has_unregistered_debit() || checkpoint(state).is_break() {
            return None;
        }
        let counter = self
            .memory
            .promote_with_failure(state, select, checkpoint)?;
        if checkpoint(state).is_break() {
            return None;
        }
        let bytes = std::mem::take(&mut self.bytes);
        Some(counter.source_receipt(bytes))
    }

    /// Transfers this guard into release-only ownership independent of the facade.
    ///
    /// The caller owns the attempt, result and destination storage under the original admission.
    /// A refusal leaves this guard unchanged.
    ///
    /// # Errors
    /// Original admission, shared-counter layout or allocation refusal.
    pub fn detach(&mut self) -> Result<DetachedMemoryReservation, MemoryDetachError<A::Error>> {
        if self.bytes == 0 {
            let (bytes, registration) = self.transfer_registration();
            return Ok(DetachedMemoryReservation::new(None, bytes, registration));
        }
        let counter = self.memory.promote()?;
        let (bytes, registration) = self.transfer_registration();
        Ok(DetachedMemoryReservation::new(
            Some(counter),
            bytes,
            registration,
        ))
    }

    /// Selects a detach failure before releasing its preparation ownership.
    ///
    /// The caller admits the state, callback, attempt, result and destination storage.
    pub fn detach_with_failure<State>(
        &mut self,
        state: &mut State,
        select: fn(&mut State, MemoryDetachError<A::Error>),
        checkpoint: fn(&mut State) -> std::ops::ControlFlow<()>,
    ) -> Option<DetachedMemoryReservation> {
        if checkpoint(state).is_break() {
            return None;
        }
        if self.bytes == 0 {
            let (bytes, registration) = self.transfer_registration();
            return Some(DetachedMemoryReservation::new(None, bytes, registration));
        }
        let counter = self
            .memory
            .promote_with_failure(state, select, checkpoint)?;
        if checkpoint(state).is_break() {
            return None;
        }
        let (bytes, registration) = self.transfer_registration();
        Some(DetachedMemoryReservation::new(
            Some(counter),
            bytes,
            registration,
        ))
    }

    /// Extends this guard after original admission.
    ///
    /// # Errors
    /// Original typed admission or accounting refusal.
    pub fn grow(&mut self, additional: u64) -> Result<(), A::Error> {
        let total = self.growth_total(additional)?;
        self.memory.charge(additional, &mut self.registration)?;
        self.bytes = total;
        Ok(())
    }

    /// Admits a destination that receives already admitted payload from another guard.
    ///
    /// The caller identifies the live payload being moved into the destination.
    /// For passive guards on the same ledger, only the remaining space is newly
    /// charged. Other guards use their normal independent admission.
    ///
    /// # Errors
    /// Original admission or accounting refusal. Both guards retain their
    /// previous values when the new space is refused.
    pub fn grow_from(
        &mut self,
        source: &mut MemoryReservation<'_, 'resources, A>,
        additional: u64,
        payload: u64,
    ) -> Result<(), A::Error> {
        if !std::ptr::eq(self.memory, source.memory)
            || !self.memory.admission().live_memory_admission_is_passive()
            || self.registration.live().is_some()
            || source.registration.live().is_some()
        {
            return self.grow(additional);
        }
        let moved = payload.min(source.bytes).min(additional);
        let total = self.memory.checked_bytes(self.bytes, additional)?;
        self.memory
            .charge(additional - moved, &mut self.registration)?;
        source.bytes -= moved;
        self.bytes = total;
        Ok(())
    }

    /// Extends this guard, selecting an original failure before retiring its attempt.
    /// The caller admits the selection state, callback, attempt, result and destination.
    pub fn grow_with_failure<State>(
        &mut self,
        additional: u64,
        state: &mut State,
        select: fn(&mut State, A::Error),
    ) -> Option<()> {
        let total = match self.growth_total(additional) {
            Ok(total) => total,
            Err(cause) => {
                select(state, cause);
                return None;
            }
        };
        self.memory
            .charge_with_failure(additional, &mut self.registration, state, select)?;
        self.bytes = total;
        Some(())
    }

    fn growth_total(&self, additional: u64) -> Result<u64, A::Error> {
        self.memory
            .checked_bytes(self.memory.retained_bytes(), additional)?;
        self.memory.checked_bytes(self.bytes, additional)
    }

    /// Releases only bytes owned by this guard.
    pub fn shrink(&mut self, bytes: u64) -> bool {
        let Some(remaining) = self.bytes.checked_sub(bytes) else {
            return false;
        };
        if let Some(registration) = self.registration.slot_mut().and_then(Option::as_mut) {
            let released = registration.shrink(bytes);
            debug_assert!(released);
        }
        self.memory.release(bytes);
        self.bytes = remaining;
        true
    }

    /// Releases all bytes owned by this guard.
    pub fn release_all(&mut self) {
        let released = self.shrink(self.bytes);
        debug_assert!(released);
    }

    /// Adopts this guard's live bytes into its original cumulative account.
    ///
    /// Returns false when the admission has no cumulative account.
    ///
    /// # Errors
    /// Original account or memory admission refusal.
    pub fn adopt(&mut self) -> Result<bool, A::Error> {
        let Some(slot) = self.registration.slot_mut() else {
            return Ok(false);
        };
        if !self.memory.admission().adopt_live_memory(slot)? {
            return Ok(false);
        }
        self.memory.release(self.bytes);
        self.bytes = 0;
        *slot = None;
        Ok(true)
    }
}

#[cfg(test)]
#[test]
fn transferring_live_payload_preserves_the_ledger_on_refusal_and_drop() {
    use crate::{ResourceBound, ResourceBoundError, ResourceBounds};

    let bounds = ResourceBounds::builder().pass_memory_bytes(48).build();
    let memory = ScopedMemory::new(&bounds);
    let mut source = memory.reserve(16).unwrap();
    let mut destination = memory.reserve(8).unwrap();
    let sibling = memory.reserve(12).unwrap();
    assert!(matches!(
        destination.grow_from(&mut source, 30, 16),
        Err(ResourceBoundError::LimitReached {
            bound: ResourceBound::PassMemory,
            limit: 48,
            attempted: 50
        })
    ));
    assert_eq!(
        (
            source.retained_bytes(),
            destination.retained_bytes(),
            memory.retained_bytes()
        ),
        (16, 8, 36)
    );
    destination.grow_from(&mut source, 24, 16).unwrap();
    assert_eq!(
        (
            source.retained_bytes(),
            destination.retained_bytes(),
            memory.retained_bytes()
        ),
        (0, 32, 44)
    );
    drop(source);
    assert_eq!(memory.retained_bytes(), 44);
    drop(destination);
    assert_eq!(memory.retained_bytes(), 12);
    drop(sibling);
    assert_eq!(memory.retained_bytes(), 0);
}

#[cfg(test)]
#[test]
fn local_reservations_only_hold_the_account_and_byte_count() {
    use crate::ResourceBounds;

    type Reservation<'a> = MemoryReservation<'a, 'a, ResourceBounds>;
    type LocalState<'a> = (&'a ScopedMemory<'a, ResourceBounds>, u64);
    assert_eq!(size_of::<Reservation<'_>>(), size_of::<LocalState<'_>>());

    let bounds = ResourceBounds::builder().pass_memory_bytes(32).build();
    let memory = ScopedMemory::new(&bounds);
    let mut reservation = memory.reserve(17).unwrap();
    reservation.grow(15).unwrap();
    assert!(reservation.grow(1).is_err());
    assert!(!reservation.adopt().unwrap());
    assert_eq!(memory.retained_bytes(), 32);
    assert!(reservation.shrink(5));
    assert_eq!(memory.retained_bytes(), 27);
    drop(reservation);
    assert_eq!(memory.retained_bytes(), 0);
}

impl<A: ResourceAdmission + ?Sized> Drop for MemoryReservation<'_, '_, A> {
    fn drop(&mut self) {
        self.memory.release(self.bytes);
    }
}

impl<A: ResourceAdmission + ?Sized> precision_wire_model::LocalScratchFrame
    for MemoryReservation<'_, '_, A>
{
    fn retire_preparation(&mut self, bytes: u64) {
        let retired = self.shrink(bytes);
        debug_assert!(retired);
    }
}

#[cfg(test)]
mod tests {
    use crate::{ResourceBound, ResourceBoundError, ResourceBounds, ScopedMemory};

    #[test]
    fn growth_selects_an_original_refusal_before_releasing_its_tentative_bytes() {
        let bounds = ResourceBounds::builder().pass_memory_bytes(32).build();
        let memory = ScopedMemory::new(&bounds);
        let sibling = memory.reserve(4).unwrap();
        let mut owner = memory.reserve(8).unwrap();
        let mut outcome = (&memory, None);
        assert_eq!(
            owner.grow_with_failure(21, &mut outcome, |(memory, outcome), cause| {
                assert_eq!(memory.retained_bytes(), 33);
                *outcome = Some(cause);
            }),
            None,
        );
        assert_eq!(
            outcome.1,
            Some(ResourceBoundError::LimitReached {
                bound: ResourceBound::PassMemory,
                limit: 32,
                attempted: 33,
            }),
        );
        assert_eq!(owner.retained_bytes(), 8);
        assert_eq!(memory.retained_bytes(), 12);
        assert_eq!(
            owner.grow_with_failure(20, &mut (), |(), cause| panic!("{cause:?}")),
            Some(())
        );
        assert_eq!(memory.retained_bytes(), 32);
        drop(owner);
        assert_eq!(memory.retained_bytes(), 4);
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
    }

    #[test]
    fn borrowed_source_debit_survives_promotion_and_reclamation_of_its_ledger() {
        fn retire_independent(receipt: impl Send + Sync + 'static) {
            drop(receipt);
        }
        const SIBLING: u64 = 4;
        const SOURCE: u64 = 5;
        const INDEPENDENT: u64 = 2;
        let bounds = ResourceBounds::default();
        let control =
            super::super::shared_memory_counter::SharedMemoryCounter::allocation_bytes().unwrap();
        for borrowed_first in [true, false] {
            let memory = ScopedMemory::new(&bounds);
            let sibling = memory.reserve(SIBLING).unwrap();
            let mut source = memory.reserve(SOURCE).unwrap();
            let borrowed = source.borrow_source_debit().unwrap();
            drop(source);
            assert_eq!(memory.retained_bytes(), SIBLING + SOURCE);
            let mut independent = memory.reserve(INDEPENDENT).unwrap();
            let detached = independent
                .detach_source_debit_with_failure(
                    &mut (),
                    |(), failure| panic!("unexpected detach refusal: {failure:?}"),
                    |()| std::ops::ControlFlow::Continue(()),
                )
                .unwrap();
            assert_eq!(
                memory.retained_bytes(),
                SIBLING + SOURCE + INDEPENDENT + control
            );
            if borrowed_first {
                drop(borrowed);
                assert_eq!(memory.retained_bytes(), SIBLING + INDEPENDENT + control);
                drop(detached);
            } else {
                drop(detached);
                memory.reclaim_shared();
                assert_eq!(memory.retained_bytes(), SIBLING + SOURCE);
                drop(borrowed);
            }
            assert_eq!(memory.retained_bytes(), SIBLING);
            drop(sibling);
            assert_eq!(memory.retained_bytes(), 0);
        }

        let receipt = {
            let memory = ScopedMemory::new(&bounds);
            let mut reservation = memory.reserve(INDEPENDENT).unwrap();
            reservation
                .detach_source_debit_with_failure(
                    &mut (),
                    |(), failure| panic!("unexpected detach refusal: {failure:?}"),
                    |()| std::ops::ControlFlow::Continue(()),
                )
                .unwrap()
        };
        retire_independent(receipt);
    }

    #[test]
    fn detached_guard_keeps_original_siblings_and_reclaims_counter() {
        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let sibling = memory.reserve(4).unwrap();
        let mut owned = memory.reserve(3).unwrap();
        let detached = owned.detach().unwrap();
        let control =
            super::super::shared_memory_counter::SharedMemoryCounter::allocation_bytes().unwrap();
        assert_eq!(memory.retained_bytes(), 7 + control);
        drop(owned);
        drop(detached);
        assert_eq!(memory.retained_bytes(), 4);
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
        assert!(memory.reserve(4).is_ok());
    }

    #[test]
    fn detached_counter_refusal_preserves_the_original_guard() {
        let control =
            super::super::shared_memory_counter::SharedMemoryCounter::allocation_bytes().unwrap();
        let bounds = ResourceBounds::builder()
            .pass_memory_bytes(control + 6)
            .build();
        let memory = ScopedMemory::new(&bounds);
        let sibling = memory.reserve(4).unwrap();
        let mut owned = memory.reserve(3).unwrap();
        assert!(matches!(
            owned.detach(),
            Err(crate::MemoryDetachError::Admission(
                ResourceBoundError::LimitReached {
                    bound: ResourceBound::PassMemory,
                    ..
                }
            ))
        ));
        assert_eq!(memory.retained_bytes(), 7);
        drop(owned);
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
    }

    #[test]
    fn stopped_counter_admission_does_not_transfer_the_original_guard() {
        use crate::{LiveMemoryReservation, MemoryDetachError, ResourceAdmission};
        use std::{cell::Cell, ops::ControlFlow};

        struct StoppingAdmission {
            bounds: ResourceBounds,
            armed: Cell<bool>,
            stopped: Cell<bool>,
        }
        impl ResourceAdmission for StoppingAdmission {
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
                registration: &mut Option<crate::LiveMemoryReservation>,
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
            fn admit_live_memory(
                &self,
                current: u64,
                additional: u64,
                _: &mut Option<LiveMemoryReservation>,
            ) -> Result<(), Self::Error> {
                if self.armed.get() {
                    self.stopped.set(true);
                }
                self.bounds
                    .checked_total(ResourceBound::PassMemory, current, additional)
                    .map(|_| ())
            }
        }
        fn select(state: &mut (&Cell<bool>, bool), _: MemoryDetachError<ResourceBoundError>) {
            state.1 = true;
        }
        fn checkpoint(state: &mut (&Cell<bool>, bool)) -> ControlFlow<()> {
            if state.0.get() {
                ControlFlow::Break(())
            } else {
                ControlFlow::Continue(())
            }
        }

        let admission = StoppingAdmission {
            bounds: ResourceBounds::default(),
            armed: Cell::new(false),
            stopped: Cell::new(false),
        };
        let memory = ScopedMemory::new(&admission);
        let sibling = memory.reserve(4).unwrap();
        let mut owned = memory.reserve(3).unwrap();
        admission.armed.set(true);
        let mut state = (&admission.stopped, false);
        assert!(
            owned
                .detach_with_failure(&mut state, select, checkpoint)
                .is_none()
        );
        assert!(admission.stopped.get());
        assert!(!state.1);
        assert_eq!(memory.retained_bytes(), 7);
        drop(owned);
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
    }

    #[test]
    fn detaching_empty_ownership_needs_no_shared_allocation() {
        let bounds = ResourceBounds::builder().pass_memory_bytes(0).build();
        let memory = ScopedMemory::new(&bounds);
        let mut empty = memory.empty_reservation();
        let detached = empty.detach().unwrap();
        drop(detached);
        assert_eq!(memory.retained_bytes(), 0);
    }

    #[test]
    fn earlier_stop_prevents_detaching_the_original_guard() {
        fn select(_: &mut (), _: crate::MemoryDetachError<ResourceBoundError>) {
            panic!("no refusal is expected");
        }
        fn stopped(_: &mut ()) -> std::ops::ControlFlow<()> {
            std::ops::ControlFlow::Break(())
        }

        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let sibling = memory.reserve(4).unwrap();
        let mut owned = memory.reserve(3).unwrap();
        assert!(
            owned
                .detach_with_failure(&mut (), select, stopped)
                .is_none()
        );
        assert_eq!(memory.retained_bytes(), 7);
        drop(owned);
        assert_eq!(memory.retained_bytes(), 4);
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
    }

    #[test]
    fn detached_guard_outlives_the_original_workspace_on_another_thread() {
        let bounds = ResourceBounds::default();
        let detached = {
            let memory = ScopedMemory::new(&bounds);
            let mut owned = memory.reserve(3).unwrap();
            owned.detach().unwrap()
        };
        std::thread::spawn(move || drop(detached)).join().unwrap();
    }

    #[test]
    fn detached_guard_does_not_require_its_admission_to_be_send() {
        use crate::ResourceAdmission;
        use std::rc::Rc;

        struct LocalAdmission {
            bounds: ResourceBounds,
            _local: Rc<()>,
        }
        impl ResourceAdmission for LocalAdmission {
            type Error = ResourceBoundError;
            type Registration = Option<crate::LiveMemoryReservation>;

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
                registration: &mut Option<crate::LiveMemoryReservation>,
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
        }
        let admission = LocalAdmission {
            bounds: ResourceBounds::default(),
            _local: Rc::new(()),
        };
        let detached = {
            let memory = ScopedMemory::new(&admission);
            let mut reservation = memory.reserve(3).unwrap();
            reservation.detach().unwrap()
        };
        std::thread::spawn(move || drop(detached)).join().unwrap();
    }

    #[test]
    fn remote_release_during_admission_is_not_restored_by_the_outer_charge() {
        use crate::{LiveMemoryReservation, ResourceAdmission};
        use std::sync::{
            Arc, Barrier,
            atomic::{AtomicBool, Ordering},
        };

        struct CoordinatedAdmission {
            bounds: ResourceBounds,
            active: AtomicBool,
            barrier: Arc<Barrier>,
        }
        impl ResourceAdmission for CoordinatedAdmission {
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
                registration: &mut Option<crate::LiveMemoryReservation>,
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
            fn admit_live_memory(
                &self,
                current: u64,
                additional: u64,
                _: &mut Option<LiveMemoryReservation>,
            ) -> Result<(), Self::Error> {
                if self.active.swap(false, Ordering::AcqRel) {
                    self.barrier.wait();
                    self.barrier.wait();
                }
                self.bounds
                    .checked_total(ResourceBound::PassMemory, current, additional)
                    .map(|_| ())
            }
        }

        let barrier = Arc::new(Barrier::new(2));
        let admission = CoordinatedAdmission {
            bounds: ResourceBounds::default(),
            active: AtomicBool::new(false),
            barrier: Arc::clone(&barrier),
        };
        let memory = ScopedMemory::new(&admission);
        let sibling = memory.reserve(4).unwrap();
        let mut owned = memory.reserve(3).unwrap();
        let detached = owned.detach().unwrap();
        admission.active.store(true, Ordering::Release);
        std::thread::scope(|scope| {
            scope.spawn(move || {
                barrier.wait();
                drop(detached);
                barrier.wait();
            });
            let later = memory.reserve(2).unwrap();
            assert_eq!(memory.retained_bytes(), 6);
            drop(later);
        });
        drop(owned);
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
    }

    #[test]
    fn reentrant_release_during_admission_preserves_the_outer_charge() {
        use crate::{DetachedMemoryReservation, LiveMemoryReservation, ResourceAdmission};
        use std::cell::RefCell;

        struct ReentrantAdmission {
            bounds: ResourceBounds,
            released: RefCell<Option<DetachedMemoryReservation>>,
        }
        impl ResourceAdmission for ReentrantAdmission {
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
                registration: &mut Option<crate::LiveMemoryReservation>,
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
            fn admit_live_memory(
                &self,
                current: u64,
                additional: u64,
                _: &mut Option<LiveMemoryReservation>,
            ) -> Result<(), Self::Error> {
                let released = self.released.borrow_mut().take();
                drop(released);
                self.bounds
                    .checked_total(ResourceBound::PassMemory, current, additional)
                    .map(|_| ())
            }
        }

        let admission = ReentrantAdmission {
            bounds: ResourceBounds::default(),
            released: RefCell::new(None),
        };
        let memory = ScopedMemory::new(&admission);
        let sibling = memory.reserve(4).unwrap();
        let mut owned = memory.reserve(3).unwrap();
        *admission.released.borrow_mut() = Some(owned.detach().unwrap());
        let later = memory.reserve(2).unwrap();
        assert_eq!(memory.retained_bytes(), 6);
        drop(later);
        drop(owned);
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
    }

    #[test]
    fn growth_and_shrink_preserve_other_live_reservations() {
        let bounds = ResourceBounds::builder().pass_memory_bytes(10).build();
        let memory = ScopedMemory::new(&bounds);
        let sibling = memory.reserve(4).unwrap();
        let mut owned = memory.reserve(3).unwrap();
        owned.grow(3).unwrap();
        assert_eq!(memory.retained_bytes(), 10);
        assert!(matches!(
            owned.grow(1),
            Err(ResourceBoundError::LimitReached {
                bound: ResourceBound::PassMemory,
                limit: 10,
                attempted: 11
            })
        ));
        assert!(!owned.shrink(7));
        assert_eq!(memory.retained_bytes(), 10);
        assert!(owned.shrink(2));
        assert_eq!(memory.retained_bytes(), 8);
        drop(owned);
        assert_eq!(memory.retained_bytes(), 4);
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
    }

    #[test]
    fn unwinding_releases_only_the_owned_guard() {
        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let sibling = memory.reserve(4).unwrap();
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let mut owned = memory.reserve(3).unwrap();
            owned.grow(2).unwrap();
            panic!("exercise unwind");
        }));
        assert_eq!(memory.retained_bytes(), 4);
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
    }

    #[test]
    fn growth_overflow_reports_the_complete_live_ledger() {
        let bounds = ResourceBounds::builder()
            .pass_memory_bytes(u64::MAX)
            .build();
        let memory = ScopedMemory::new(&bounds);
        let mut owned = memory.reserve(u64::MAX - 5).unwrap();
        let sibling = memory.reserve(5).unwrap();
        assert!(matches!(
            owned.grow(6),
            Err(ResourceBoundError::AccountingOverflow {
                bound: ResourceBound::PassMemory,
                current: u64::MAX,
                additional: 6
            })
        ));
        assert_eq!(memory.retained_bytes(), u64::MAX);
        drop(sibling);
        drop(owned);
        assert_eq!(memory.retained_bytes(), 0);
    }
}
