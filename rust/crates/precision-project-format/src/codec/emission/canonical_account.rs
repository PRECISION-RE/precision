use std::cell::RefCell;
use std::fmt;
use std::ops::ControlFlow;

use precision_resource_bounds::{MemoryReservation, ResourceAdmission, ScopedMemory};
use precision_wire_model::{ReleaseToken, ScratchAccount, ScratchRefusal, TypedFailureCapture};

use crate::codec::CheckedEmissionError;

pub(super) struct CanonicalAccount<'pass, 'workspace, 'resources, A: ResourceAdmission + ?Sized> {
    memory: &'workspace ScopedMemory<'resources, A>,
    failure: &'pass RefCell<Option<super::account_failure::AccountFailure<A::Error>>>,
    capture: &'pass TypedFailureCapture,
    _residency: MemoryReservation<'workspace, 'resources, A>,
}

impl<'pass, 'workspace, 'resources, A: ResourceAdmission + ?Sized>
    CanonicalAccount<'pass, 'workspace, 'resources, A>
{
    pub(super) fn new<C: std::error::Error + 'static>(
        memory: &'workspace ScopedMemory<'resources, A>,
        failure: &'pass RefCell<Option<super::account_failure::AccountFailure<A::Error>>>,
        capture: &'pass TypedFailureCapture,
    ) -> Result<ControlFlow<(), Self>, CheckedEmissionError<A::Error, C>> {
        if precision_wire_model::projection_checkpoint()
            .map_err(CheckedEmissionError::Projection)?
            .is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        let residency = memory.reserve(size_of::<Option<Self>>() as u64);
        if precision_wire_model::projection_checkpoint()
            .map_err(CheckedEmissionError::Projection)?
            .is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        let residency = residency.map_err(CheckedEmissionError::Admission)?;
        Ok(ControlFlow::Continue(Self {
            memory,
            failure,
            capture,
            _residency: residency,
        }))
    }

    fn refuse(&self, error: A::Error) -> ScratchRefusal {
        self.retain_failure(super::account_failure::AccountFailure::Admission(error));
        ScratchRefusal
    }

    fn refuse_diagnostic(&self, error: crate::codec::DiagnosticPreparationError<A::Error>) {
        self.retain_failure(super::account_failure::AccountFailure::Diagnostic(error));
    }

    fn refuse_scratch(&self, error: crate::codec::ScratchReservationError<A::Error>) {
        match error {
            crate::codec::ScratchReservationError::Admission(source) => {
                self.refuse(source);
            }
            source => self.retain_failure(super::account_failure::AccountFailure::Scratch(source)),
        }
    }

    fn select_scratch(
        account: &mut &Self,
        source: crate::codec::ScratchReservationError<A::Error>,
    ) {
        account.refuse_scratch(source);
    }

    fn scratch_checkpoint(_: &mut &Self) -> ControlFlow<()> {
        precision_wire_model::projection_checkpoint().unwrap_or(ControlFlow::Break(()))
    }

    fn retain_failure(&self, error: super::account_failure::AccountFailure<A::Error>) {
        if self.failure.borrow().is_some() || !matches!(self.capture.capture(), Ok(true)) {
            return;
        }
        let losing = {
            let mut first = self.failure.borrow_mut();
            if first.is_none() {
                *first = Some(error);
                None
            } else {
                Some(error)
            }
        };
        drop(losing);
    }
}

impl<A: ResourceAdmission + ?Sized> fmt::Debug for CanonicalAccount<'_, '_, '_, A> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("CanonicalAccount")
            .finish_non_exhaustive()
    }
}

impl<A: ResourceAdmission + ?Sized> Drop for CanonicalAccount<'_, '_, '_, A> {
    fn drop(&mut self) {
        self.memory.reclaim_shared();
    }
}

impl<A: ResourceAdmission + ?Sized> ScratchAccount for CanonicalAccount<'_, '_, '_, A> {
    fn checkpoint(&self) -> ControlFlow<()> {
        self.local_source_checkpoint()
            .unwrap_or(ControlFlow::Continue(()))
    }

    fn local_source_checkpoint(&self) -> Option<ControlFlow<()>> {
        Some(match self.memory.admission().local_source_checkpoint()? {
            Ok(()) => ControlFlow::Continue(()),
            Err(source) => {
                self.refuse(source);
                ControlFlow::Break(())
            }
        })
    }

    fn local_scratch_guard_bytes(&self) -> usize {
        // Both local entry points admit their own MemoryReservation.
        0
    }

    fn with_local_scratch(
        &self,
        bytes: u64,
        resume: &mut dyn FnMut(),
    ) -> Result<(), ScratchRefusal> {
        crate::codec::scratch_reservation::with_local(
            self.memory,
            bytes,
            &mut &*self,
            Self::select_scratch,
            resume,
        )
    }

    fn with_local_scratch_phases(
        &self,
        resident: u64,
        after_admission: u64,
        resume: &mut dyn FnMut(),
    ) -> Result<(), ScratchRefusal> {
        crate::codec::scratch_reservation::with_local_phases(
            self.memory,
            resident,
            after_admission,
            &mut &*self,
            Self::select_scratch,
            resume,
        )
    }

    fn with_prepared_local_scratch(
        &self,
        bytes: u64,
        resume: &mut dyn FnMut(Option<&mut dyn precision_wire_model::LocalScratchFrame>),
    ) -> Result<(), ScratchRefusal> {
        crate::codec::scratch_reservation::with_prepared_local(
            self.memory,
            bytes,
            &mut &*self,
            Self::select_scratch,
            resume,
        )
    }

    fn finalize_diagnostic(
        &self,
        owner: &mut (dyn std::any::Any + Send + Sync),
    ) -> Result<ControlFlow<(), bool>, precision_wire_model::SourceDiagnosticFinalizationError>
    {
        fn select<A: ResourceAdmission + ?Sized>(
            account: &mut &CanonicalAccount<'_, '_, '_, A>,
            source: crate::codec::DiagnosticPreparationError<A::Error>,
        ) {
            account.refuse_diagnostic(source);
        }
        let mut state = self;
        crate::codec::diagnostic_preparation::finalize(self.memory, owner, &mut state, select::<A>)
    }

    fn prepare_diagnostic(
        &self,
        count: u64,
        element_size: u64,
    ) -> Result<Option<precision_wire_model::SourceDiagnosticParts>, ScratchRefusal> {
        fn select<A: ResourceAdmission + ?Sized>(
            account: &mut &CanonicalAccount<'_, '_, '_, A>,
            source: crate::codec::DiagnosticPreparationError<A::Error>,
        ) {
            account.refuse_diagnostic(source);
        }
        fn check<A: ResourceAdmission + ?Sized>(
            _: &mut &CanonicalAccount<'_, '_, '_, A>,
        ) -> ControlFlow<()> {
            match precision_wire_model::projection_checkpoint() {
                Ok(flow) => flow,
                Err(_) => ControlFlow::Break(()),
            }
        }
        let mut state = self;
        crate::codec::diagnostic_preparation::prepare_with_bootstrap(
            self.memory,
            count,
            element_size,
            &mut state,
            select::<A>,
            check::<A>,
        )
    }

    fn admit_entries(&self, count: u64) -> Result<(), ScratchRefusal> {
        crate::codec::scratch_reservation::admit_entries(self.memory, count, |error| {
            self.refuse(error)
        })
    }

    fn reserve(
        &self,
        count: u64,
        element_size: u64,
    ) -> Result<precision_wire_model::SourceScratchReceipt, ScratchRefusal> {
        crate::codec::scratch_reservation::reserve(
            self.memory,
            count,
            element_size,
            "canonical release exceeds owned reservation",
            &mut &*self,
            Self::select_scratch,
            Self::scratch_checkpoint,
        )
    }

    fn reserve_scoped(
        &self,
        count: u64,
        element_size: u64,
    ) -> Result<precision_wire_model::ScopedSourceScratchReceipt<'_>, ScratchRefusal> {
        crate::codec::scratch_reservation::reserve_scoped(
            self.memory,
            count,
            element_size,
            "canonical release exceeds owned reservation",
            &mut &*self,
            Self::select_scratch,
            Self::scratch_checkpoint,
        )
    }

    #[expect(
        clippy::unreachable,
        reason = "every grant is a managed receipt, which never releases through the account"
    )]
    fn release(&self, _: ReleaseToken, _: u64, _: u64) {
        unreachable!("canonical scratch uses managed receipts");
    }
}

#[cfg(test)]
mod tests {
    use std::{cell::RefCell, convert::Infallible, ops::ControlFlow};

    use precision_resource_bounds::{ResourceBounds, ScopedMemory};
    use precision_wire_model::SourceContext;

    use super::CanonicalAccount;

    #[test]
    fn equal_canonical_grants_retire_independently_from_the_original_workspace() {
        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let sibling = memory.reserve(4).unwrap();
        let result = precision_wire_model::with_typed_failure_scope(|capture| {
            let failure = RefCell::new(None);
            let ControlFlow::Continue(account) =
                CanonicalAccount::new::<Infallible>(&memory, &failure, capture).unwrap()
            else {
                panic!("unexpected canonical stop");
            };
            let context = SourceContext::charged(&account);
            let first = context.reserve(1, 8).unwrap();
            let second = context.reserve(1, 8).unwrap();
            let both = memory.retained_bytes();
            drop(second);
            let one = memory.retained_bytes();
            assert!(one < both);
            drop(first);
            assert!(memory.retained_bytes() < one);
            assert!(failure.borrow().is_none());
            drop(account);
            assert_eq!(memory.retained_bytes(), 4);
            Ok::<_, Infallible>(())
        });
        assert!(result.is_ok());
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
    }

    #[test]
    fn canonical_grant_completes_sibling_release_inside_the_original_admission() {
        use crate::codec::scratch_reservation_test_support::SourceReentryAdmission;

        let admission = SourceReentryAdmission::new();
        let memory = ScopedMemory::new(&admission);
        let mut sibling = memory.reserve(1).unwrap();
        admission.set_sibling(sibling.detach().unwrap());
        drop(sibling);
        let result = precision_wire_model::with_typed_failure_scope(|capture| {
            let failure = RefCell::new(None);
            let ControlFlow::Continue(account) =
                CanonicalAccount::new::<Infallible>(&memory, &failure, capture).unwrap()
            else {
                panic!("unexpected canonical stop");
            };
            let context = SourceContext::charged(&account);
            admission.arm();
            let grant = context.reserve(1, 1).unwrap();
            assert!(admission.released());
            assert!(failure.borrow().is_none());
            drop(grant);
            drop(account);
            Ok::<_, Infallible>(())
        });
        assert!(result.is_ok());
        assert_eq!(memory.retained_bytes(), 0);
    }

    #[test]
    fn canonical_grant_reenters_and_releases_sibling_in_the_same_context() {
        use crate::codec::scratch_reservation_test_support::{
            SourceReentryAdmission, with_source_admission_action,
        };
        use std::cell::Cell;

        let admission = SourceReentryAdmission::new();
        let memory = ScopedMemory::new(&admission);
        let nested_completed = Cell::new(false);
        let released = Cell::new(false);
        let result = precision_wire_model::with_typed_failure_scope(|capture| {
            let failure = RefCell::new(None);
            let ControlFlow::Continue(account) =
                CanonicalAccount::new::<Infallible>(&memory, &failure, capture).unwrap()
            else {
                panic!("unexpected canonical stop");
            };
            let context = SourceContext::charged(&account);
            let sibling = RefCell::new(Some(context.reserve(1, 1).unwrap()));
            let action = || {
                let grant = sibling
                    .borrow_mut()
                    .take()
                    .expect("same context sibling is live");
                drop(grant);
                released.set(true);
                let nested = context.reserve(1, 1).unwrap();
                nested_completed.set(true);
                drop(nested);
            };
            admission.arm();
            with_source_admission_action(&action, || {
                let outer = context.reserve(1, 1).unwrap();
                assert!(released.get());
                assert!(nested_completed.get());
                assert!(admission.distinct_nested_slot());
                assert!(sibling.borrow().is_none());
                drop(outer);
            });
            assert!(failure.borrow().is_none());
            Ok::<_, Infallible>(())
        });
        assert!(result.is_ok());
        assert!(released.get());
        assert!(nested_completed.get());
        assert_eq!(memory.retained_bytes(), 0);
    }
}
