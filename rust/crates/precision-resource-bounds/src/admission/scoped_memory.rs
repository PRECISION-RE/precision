use std::cell::Cell;
use std::sync::atomic::Ordering;

use super::error::MemoryDetachError;
use super::shared_memory_counter::{CounterState, SharedMemoryCounter};
use super::workspace_ledger::WorkspaceLedger;
use super::{MemoryReservation, ResourceAdmission};
use crate::{ResourceBound, ResourceBoundError};

mod delegated_memory;
pub use delegated_memory::DelegatedMemory;

/// Simultaneously retained scratch charged to one original admission.
///
/// ```compile_fail
/// use precision_resource_bounds::{ResourceBounds, ScopedMemory};
/// let bounds = ResourceBounds::default();
/// let _ = ScopedMemory::builder().admission(&bounds).build();
/// ```
#[derive(Debug, bon::Builder)]
#[builder(start_fn(vis = ""), builder_type(vis = ""))]
pub struct ScopedMemory<'resources, A: ResourceAdmission + ?Sized> {
    admission: &'resources A,
    #[builder(default)]
    ledger: WorkspaceLedger,
}

impl<'resources, A: ResourceAdmission + ?Sized> ScopedMemory<'resources, A> {
    /// Starts scratch accounting against the original admission.
    #[must_use]
    pub fn new(admission: &'resources A) -> Self {
        Self::builder().admission(admission).build()
    }

    /// Original admission shared by this workspace.
    #[must_use]
    pub const fn admission(&self) -> &'resources A {
        self.admission
    }

    pub(super) fn owns_counter(&self, counter: &SharedMemoryCounter) -> bool {
        self.ledger
            .shared
            .borrow()
            .as_ref()
            .is_some_and(|current| current.same_workspace(counter))
    }

    /// Prepares an exact diagnostic owner set through the issuing workspace.
    ///
    /// The caller admits the complete set and continuation before this call.
    /// The continuation may seal only after its final accepted output checkpoint.
    ///
    /// # Errors
    /// A different workspace owns a reservation or the original provider refuses preparation.
    pub fn prepare_diagnostic_retention(
        &self,
        reservations: &mut [&mut super::DetachedMemoryReservation],
        resume: &mut super::DiagnosticContinuation<'_>,
    ) -> Result<(), super::DiagnosticRetentionError<A::Error>> {
        if self.receive_diagnostic_retention(reservations, resume)? {
            for reservation in reservations {
                reservation.seal_prepared();
            }
        }
        Ok(())
    }

    /// Prepares the same exact registrations for an enclosing output that is still tentative.
    ///
    /// The continuation performs the currently authorized operation. It selects
    /// registration only if that operation completes. Once the provider also
    /// returns normally, the newly prepared destination takes the original
    /// live registrations. An explicit live-only authorization leaves them
    /// with their diagnostic backing.
    ///
    /// # Errors
    /// Original workspace, destination allocation or provider refusal.
    pub fn prepare_pending_diagnostic_retention<'workspace>(
        &'workspace self,
        reservations: &mut [&mut super::DetachedMemoryReservation],
        resume: &mut super::DiagnosticContinuation<'_>,
    ) -> Result<
        super::PendingDiagnosticRetention<'workspace>,
        super::DiagnosticRetentionError<A::Error>,
    > {
        use super::DiagnosticRetentionError;

        let bytes =
            std::alloc::Layout::array::<super::DetachedMemoryReservation>(reservations.len())
                .ok()
                .and_then(|layout| u64::try_from(layout.size()).ok())
                .ok_or(DiagnosticRetentionError::DestinationLayout)?;
        let destination = if bytes == 0 {
            None
        } else {
            let mut reservation = self
                .reserve(bytes)
                .map_err(DiagnosticRetentionError::Admission)?;
            Some(
                reservation
                    .detach()
                    .map_err(DiagnosticRetentionError::DestinationDetach)?,
            )
        };
        let mut pending = super::PendingDiagnosticRetention {
            reservations: Vec::new(),
            _destination: destination,
            workspace: std::marker::PhantomData,
        };
        // An empty Vec's exact allocation requests its full fresh layout from Global.
        pending
            .reservations
            .try_reserve_exact(reservations.len())
            .map_err(DiagnosticRetentionError::DestinationAllocation)?;
        if self.receive_diagnostic_retention(reservations, resume)? {
            for owner in reservations {
                pending.reservations.push(std::mem::replace(
                    *owner,
                    super::DetachedMemoryReservation::new(None, 0, None),
                ));
            }
        } else {
            // Nothing was retained, so the destination and its admission are released with the pending value.
            return Ok(super::PendingDiagnosticRetention {
                reservations: Vec::new(),
                _destination: None,
                workspace: std::marker::PhantomData,
            });
        }
        Ok(pending)
    }

    fn receive_diagnostic_retention(
        &self,
        reservations: &mut [&mut super::DetachedMemoryReservation],
        resume: &mut super::DiagnosticContinuation<'_>,
    ) -> Result<bool, super::DiagnosticRetentionError<A::Error>> {
        use super::DiagnosticRetentionError;
        use super::diagnostic_continuation_state::{
            DiagnosticContinuationGuard, DiagnosticContinuationState,
        };

        if reservations
            .iter()
            .any(|owner| !owner.belongs_to_workspace(self))
        {
            return Err(DiagnosticRetentionError::WorkspaceMismatch);
        }
        let state = Cell::new(DiagnosticContinuationState::Pending);
        let mismatched = Cell::new(false);
        let result = self.admission.prepare_diagnostic_retention(
            super::DiagnosticReservations {
                reservations,
                state: &state,
            },
            &mut |prepared| {
                if !std::ptr::eq(prepared.state, &raw const state) {
                    mismatched.set(true);
                    return;
                }
                if !mismatched.get() && state.get() == DiagnosticContinuationState::Pending {
                    let guard = DiagnosticContinuationGuard::enter(&state);
                    resume(prepared);
                    guard.finish();
                }
            },
        );
        match state.get() {
            DiagnosticContinuationState::Finished => return Ok(false),
            DiagnosticContinuationState::FinishedWithSeal => return Ok(true),
            DiagnosticContinuationState::Aborted => return Err(DiagnosticRetentionError::Aborted),
            _ => {}
        }
        if mismatched.get() {
            return Err(DiagnosticRetentionError::AuthorityMismatch);
        }
        result.map_err(DiagnosticRetentionError::Admission)?;
        Err(DiagnosticRetentionError::Unreported)
    }

    /// Bytes retained by live reservations.
    #[must_use]
    pub fn retained_bytes(&self) -> u64 {
        self.reclaim_shared();
        self.ledger.shared.borrow().as_ref().map_or_else(
            || self.ledger.retained.get(),
            SharedMemoryCounter::retained_bytes,
        )
    }

    /// Admits scratch before ownership.
    ///
    /// # Errors
    /// Original typed admission or arithmetic refusal.
    pub fn reserve(&self, bytes: u64) -> Result<MemoryReservation<'_, 'resources, A>, A::Error> {
        let mut registration = A::Registration::default();
        self.charge(bytes, &mut registration)?;
        Ok(MemoryReservation::new(self, bytes, registration))
    }

    /// Selects an admission failure before releasing its attempt ownership.
    ///
    /// The caller admits the state, callback, attempt, result and destination storage.
    pub fn reserve_with_failure<State>(
        &self,
        bytes: u64,
        state: &mut State,
        select: fn(&mut State, A::Error),
    ) -> Option<MemoryReservation<'_, 'resources, A>> {
        let mut registration = A::Registration::default();
        self.charge_with_failure(bytes, &mut registration, state, select)?;
        Some(MemoryReservation::new(self, bytes, registration))
    }

    /// Admits one independent source scratch grant through the original provider.
    ///
    /// The caller admits the attempt, selection, result and destination storage.
    /// A refusal is selected before the tentative debit is released.
    pub fn reserve_source_scratch_with_failure<State>(
        &self,
        bytes: u64,
        state: &mut State,
        select: fn(&mut State, A::Error),
    ) -> Option<MemoryReservation<'_, 'resources, A>> {
        let mut registration = A::Registration::default();
        let current = match self.reserve_numeric(bytes) {
            Ok(current) => current,
            Err(error) => {
                select(state, error);
                return None;
            }
        };
        let mut pending = PendingMemoryCharge {
            memory: self,
            bytes,
            committed: false,
        };
        if let Err(error) = self
            .admission
            .admit_source_scratch(current, bytes, &mut registration)
        {
            select(state, error);
            return None;
        }
        pending.committed = true;
        Some(MemoryReservation::new(self, bytes, registration))
    }

    /// An empty guard that admits any later growth through this workspace.
    #[must_use]
    pub fn empty_reservation(&self) -> MemoryReservation<'_, 'resources, A> {
        MemoryReservation::new(self, 0, A::Registration::default())
    }

    /// Admits retained entries under the original entry budget.
    ///
    /// # Errors
    /// Original typed entry admission refusal.
    pub fn admit_entries(&self, count: u64) -> Result<(), A::Error> {
        self.admission.check(ResourceBound::EntryCount, count)
    }

    /// Checks scratch arithmetic using the original refusal owner.
    ///
    /// # Errors
    /// Original typed accounting overflow.
    pub fn checked_bytes(&self, current: u64, additional: u64) -> Result<u64, A::Error> {
        current.checked_add(additional).ok_or_else(|| {
            self.refuse(ResourceBoundError::AccountingOverflow {
                bound: ResourceBound::PassMemory,
                current,
                additional,
            })
        })
    }

    /// Reports a scratch accounting refusal to the original admission.
    #[must_use]
    pub fn refuse(&self, cause: ResourceBoundError) -> A::Error {
        self.admission.resource_refusal(cause)
    }

    /// Checks scratch multiplication using the original refusal owner.
    ///
    /// # Errors
    /// Original typed multiplication overflow.
    pub fn checked_product(&self, multiplicand: u64, multiplier: u64) -> Result<u64, A::Error> {
        multiplicand.checked_mul(multiplier).ok_or_else(|| {
            self.refuse(ResourceBoundError::MultiplicationOverflow {
                bound: ResourceBound::PassMemory,
                multiplicand,
                multiplier,
                maximum: u64::MAX,
            })
        })
    }

    pub(super) fn charge(
        &self,
        bytes: u64,
        registration: &mut A::Registration,
    ) -> Result<(), A::Error> {
        let current = self.reserve_numeric(bytes)?;
        let mut pending = PendingMemoryCharge {
            memory: self,
            bytes,
            committed: false,
        };
        self.admission
            .admit_live_memory(current, bytes, registration)?;
        pending.committed = true;
        Ok(())
    }

    pub(super) fn charge_with_failure<State>(
        &self,
        bytes: u64,
        registration: &mut A::Registration,
        state: &mut State,
        select: fn(&mut State, A::Error),
    ) -> Option<()> {
        let current = match self.reserve_numeric(bytes) {
            Ok(current) => current,
            Err(error) => {
                select(state, error);
                return None;
            }
        };
        let mut pending = PendingMemoryCharge {
            memory: self,
            bytes,
            committed: false,
        };
        if let Err(error) = self
            .admission
            .admit_live_memory(current, bytes, registration)
        {
            select(state, error);
            return None;
        }
        pending.committed = true;
        Some(())
    }

    pub(super) fn release(&self, bytes: u64) {
        self.ledger.release(bytes);
    }

    pub(super) fn borrow_source_debit(
        &self,
        bytes: u64,
    ) -> precision_wire_model::ScopedSourceScratchReceipt<'_> {
        precision_wire_model::ScopedSourceScratchReceipt::borrowed_debit(&self.ledger, bytes)
    }

    fn reserve_numeric(&self, bytes: u64) -> Result<u64, A::Error> {
        self.reclaim_shared();
        let shared = self.ledger.shared.borrow();
        if let Some(counter) = shared.as_ref() {
            let previous =
                counter
                    .retained()
                    .try_update(Ordering::AcqRel, Ordering::Acquire, |current| {
                        current.checked_add(bytes)
                    });
            drop(shared);
            return match previous {
                Ok(current) => Ok(current),
                Err(current) => self.checked_bytes(current, bytes).map(|_| current),
            };
        }
        drop(shared);
        let current = self.ledger.retained.get();
        let total = self.checked_bytes(current, bytes)?;
        self.ledger.retained.set(total);
        Ok(current)
    }

    /// Retires the workspace's shared ledger once its independent charges have all been released.
    ///
    /// # Panics
    /// Never: a shared counter retains at least its own control bytes.
    #[expect(
        clippy::expect_used,
        reason = "the retained bytes of a shared counter include its control bytes"
    )]
    pub fn reclaim_shared(&self) {
        let Some(counter) = self.ledger.shared.borrow_mut().take() else {
            return;
        };
        match counter.try_reclaim() {
            Ok(CounterState {
                retained,
                control_bytes,
                registration,
            }) => {
                let current = retained.into_inner();
                let remaining = current
                    .checked_sub(control_bytes)
                    .expect("shared counter exceeds retained bytes");
                self.ledger.retained.set(remaining);
                drop(registration);
            }
            Err(counter) => *self.ledger.shared.borrow_mut() = Some(counter),
        }
    }

    #[expect(
        clippy::expect_used,
        reason = "a promotion without a counter has selected its failure"
    )]
    pub(super) fn promote(&self) -> Result<SharedMemoryCounter, MemoryDetachError<A::Error>> {
        let mut failure = None;
        match self.promote_with_failure(
            &mut failure,
            |slot, error| *slot = Some(error),
            |_| std::ops::ControlFlow::Continue(()),
        ) {
            Some(counter) => Ok(counter),
            None => Err(failure.expect("counter promotion failure")),
        }
    }

    pub(super) fn promote_with_failure<State>(
        &self,
        state: &mut State,
        select: fn(&mut State, MemoryDetachError<A::Error>),
        checkpoint: fn(&mut State) -> std::ops::ControlFlow<()>,
    ) -> Option<SharedMemoryCounter> {
        fn admission<State, E: std::error::Error + 'static>(
            state: &mut (&mut State, fn(&mut State, MemoryDetachError<E>)),
            error: E,
        ) {
            (state.1)(state.0, MemoryDetachError::Admission(error));
        }
        if let Some(counter) = self.ledger.shared.borrow().as_ref() {
            return Some(counter.clone());
        }
        let Some(control_bytes) = SharedMemoryCounter::allocation_bytes() else {
            select(state, MemoryDetachError::Layout);
            return None;
        };
        let mut selection = (state, select);
        let mut control =
            self.reserve_with_failure(control_bytes, &mut selection, admission::<State, A::Error>)?;
        if checkpoint(selection.0).is_break() {
            return None;
        }
        let prepared = match SharedMemoryCounter::prepare() {
            Ok(prepared) => prepared,
            Err(error) => {
                (selection.1)(selection.0, MemoryDetachError::Allocation(error));
                return None;
            }
        };
        if checkpoint(selection.0).is_break() {
            return None;
        }
        let existing = self.ledger.shared.borrow().as_ref().cloned();
        if let Some(existing) = existing {
            drop(prepared);
            drop(control);
            return Some(existing);
        }
        let retained = self.ledger.retained.get();
        let (transferred, registration) = control.transfer_registration();
        debug_assert_eq!(transferred, control_bytes);
        let counter = SharedMemoryCounter::publish(prepared, retained, control_bytes, registration);
        *self.ledger.shared.borrow_mut() = Some(counter.clone());
        Some(counter)
    }
}

struct PendingMemoryCharge<'memory, 'resources, A: ResourceAdmission + ?Sized> {
    memory: &'memory ScopedMemory<'resources, A>,
    bytes: u64,
    committed: bool,
}

impl<A: ResourceAdmission + ?Sized> Drop for PendingMemoryCharge<'_, '_, A> {
    fn drop(&mut self) {
        if !self.committed {
            self.memory.release(self.bytes);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::ScopedMemory;

    #[test]
    fn admission_failure_is_selected_before_the_pending_charge_is_released() {
        use crate::{ResourceBound, ResourceBoundError, ResourceBounds};

        fn select(
            state: &mut (
                &ScopedMemory<'_, ResourceBounds>,
                Option<(u64, ResourceBoundError)>,
            ),
            error: ResourceBoundError,
        ) {
            state.1 = Some((state.0.retained_bytes(), error));
        }

        let bounds = ResourceBounds::builder().pass_memory_bytes(4).build();
        let memory = ScopedMemory::new(&bounds);
        let sibling = memory.reserve(3).unwrap();
        let mut selected = (&memory, None);
        assert!(
            memory
                .reserve_with_failure(2, &mut selected, select)
                .is_none()
        );
        assert!(matches!(
            selected.1,
            Some((
                5,
                ResourceBoundError::LimitReached {
                    bound: ResourceBound::PassMemory,
                    limit: 4,
                    attempted: 5
                }
            ))
        ));
        assert_eq!(memory.retained_bytes(), 3);
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
    }

    #[test]
    fn source_scratch_uses_its_explicit_policy_and_selects_refusal_before_release() {
        use crate::{
            LiveMemoryReservation, ResourceAdmission, ResourceBound, ResourceBoundError,
            ResourceBounds,
        };
        use std::cell::Cell;

        struct Admission {
            bounds: ResourceBounds,
            attempts: Cell<usize>,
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
                self.attempts.set(self.attempts.get() + 1);
                self.checked_total(ResourceBound::PassMemory, current, additional)
                    .map(|_| ())
            }
        }
        fn select(
            state: &mut (
                &ScopedMemory<'_, Admission>,
                Option<(u64, ResourceBoundError)>,
            ),
            error: ResourceBoundError,
        ) {
            state.1 = Some((state.0.retained_bytes(), error));
        }

        let admission = Admission {
            bounds: ResourceBounds::builder().pass_memory_bytes(4).build(),
            attempts: Cell::new(0),
        };
        let memory = ScopedMemory::new(&admission);
        let sibling = memory.reserve(2).unwrap();
        let mut selected = (&memory, None);
        let grant = memory
            .reserve_source_scratch_with_failure(2, &mut selected, select)
            .unwrap();
        assert_eq!(admission.attempts.get(), 1);
        assert_eq!(memory.retained_bytes(), 4);
        assert!(
            memory
                .reserve_source_scratch_with_failure(1, &mut selected, select)
                .is_none()
        );
        assert!(matches!(
            selected.1,
            Some((
                5,
                ResourceBoundError::LimitReached {
                    bound: ResourceBound::PassMemory,
                    limit: 4,
                    attempted: 5
                }
            ))
        ));
        assert_eq!(admission.attempts.get(), 2);
        assert_eq!(memory.retained_bytes(), 4);
        drop(grant);
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
    }

    #[test]
    fn workspace_exposes_the_original_admission() {
        let bounds = crate::ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        assert!(std::ptr::eq(memory.admission(), &raw const bounds));
    }

    #[test]
    fn empty_guard_does_not_admit_until_growth() {
        use crate::{ResourceAdmission, ResourceBound, ResourceBoundError};
        use std::cell::Cell;
        struct CountingAdmission(Cell<usize>);
        impl ResourceAdmission for CountingAdmission {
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
            fn check(&self, _: ResourceBound, _: u64) -> Result<(), Self::Error> {
                self.0.set(self.0.get() + 1);
                Ok(())
            }
            fn checked_total(
                &self,
                _: ResourceBound,
                current: u64,
                additional: u64,
            ) -> Result<u64, Self::Error> {
                self.0.set(self.0.get() + 1);
                Ok(current + additional)
            }
        }
        let admission = CountingAdmission(Cell::new(0));
        let memory = ScopedMemory::new(&admission);
        let mut guard = memory.empty_reservation();
        assert_eq!(admission.0.get(), 0);
        guard.grow(1).unwrap();
        assert_eq!(admission.0.get(), 1);
        drop(guard);
        assert_eq!(memory.retained_bytes(), 0);
    }

    #[test]
    fn unwinding_admission_rolls_back_only_the_pending_charge() {
        use crate::{
            LiveMemoryReservation, ResourceAdmission, ResourceBound, ResourceBoundError,
            ResourceBounds,
        };
        use std::cell::Cell;

        struct PanickingAdmission {
            bounds: ResourceBounds,
            panic: Cell<bool>,
        }
        impl ResourceAdmission for PanickingAdmission {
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
                assert!(!self.panic.get(), "exercise admission unwind");
                self.bounds
                    .checked_total(ResourceBound::PassMemory, current, additional)
                    .map(|_| ())
            }
        }

        let admission = PanickingAdmission {
            bounds: ResourceBounds::default(),
            panic: Cell::new(false),
        };
        let memory = ScopedMemory::new(&admission);
        let sibling = memory.reserve(4).unwrap();
        admission.panic.set(true);
        let unwind = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| memory.reserve(3)));
        assert!(unwind.is_err());
        assert_eq!(memory.retained_bytes(), 4);
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
    }
}
