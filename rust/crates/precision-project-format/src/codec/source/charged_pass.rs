//! The scratch account of one source pass: its reservations are admitted by the codec memory, and their
//! typed causes are recorded where the traversal reports its first failure.

use std::cell::RefCell;
use std::convert::Infallible;
use std::fmt;
use std::ops::ControlFlow;

use precision_resource_bounds::ResourceAdmission;
use precision_wire_model::{
    ReleaseToken, ScratchAccount, ScratchRefusal, SourcePosition, SourcePublicationLoan,
};

use crate::codec::SourceError;
use precision_resource_bounds::{MemoryReservation, ScopedMemory};

/// Charges a source pass's retained state to its codec memory.
///
/// A refusal records the original typed admission cause at the pass offset, first cause wins, and returns the
/// neutral refusal to the model. Each grant owns its original workspace registration.
#[derive(bon::Builder)]
#[builder(start_fn(vis = ""), builder_type(vis = ""))]
pub(in crate::codec) struct ChargedPass<
    'pass,
    'workspace,
    'resources,
    A: ResourceAdmission + ?Sized,
    Residency = MemoryReservation<'workspace, 'resources, A>,
> {
    memory: &'workspace ScopedMemory<'resources, A>,
    offset: usize,
    failure: &'pass RefCell<Option<SourceError<A::Error, Infallible>>>,
    typed_failure: Option<&'pass precision_wire_model::TypedFailureCapture>,
    checkpoint: Option<&'pass dyn Fn(usize) -> ControlFlow<()>>,
    #[builder(name = residency)]
    _residency: Residency,
}

impl<'pass, 'workspace, 'resources, A: ResourceAdmission + ?Sized>
    ChargedPass<'pass, 'workspace, 'resources, A>
{
    /// The account of the pass that starts at `offset` and reports its first failure into `failure`.
    pub(in crate::codec) fn new(
        memory: &'workspace ScopedMemory<'resources, A>,
        offset: usize,
        failure: &'pass RefCell<Option<SourceError<A::Error, Infallible>>>,
        typed_failure: Option<&'pass precision_wire_model::TypedFailureCapture>,
        checkpoint: Option<&'pass dyn Fn(usize) -> ControlFlow<()>>,
    ) -> Result<ControlFlow<(), Self>, SourceError<A::Error, Infallible>> {
        if precision_wire_model::projection_checkpoint()
            .map_err(SourceError::from)?
            .is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        let residency = memory.reserve(size_of::<Self>() as u64);
        if precision_wire_model::projection_checkpoint()
            .map_err(SourceError::from)?
            .is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        let residency = residency.map_err(|source| SourceError::Admission { offset, source })?;
        Ok(ControlFlow::Continue(
            Self::builder()
                .memory(memory)
                .offset(offset)
                .failure(failure)
                .maybe_typed_failure(typed_failure)
                .maybe_checkpoint(checkpoint)
                .residency(residency)
                .build(),
        ))
    }
}

impl<'pass, 'workspace, 'resources, A: ResourceAdmission + ?Sized>
    ChargedPass<'pass, 'workspace, 'resources, A, ()>
{
    /// Uses the bridge guard that already admits the whole account state.
    pub(super) fn in_admitted_scope(
        memory: &'workspace ScopedMemory<'resources, A>,
        offset: usize,
        failure: &'pass RefCell<Option<SourceError<A::Error, Infallible>>>,
        capture: &'pass precision_wire_model::TypedFailureCapture,
        checkpoint: &'pass dyn Fn(usize) -> ControlFlow<()>,
    ) -> Self {
        Self {
            memory,
            offset,
            failure,
            typed_failure: Some(capture),
            checkpoint: Some(checkpoint),
            _residency: (),
        }
    }

    /// Selects a replay refusal through this source account's original cause.
    pub(super) fn retain_proved_failure(
        &self,
        error: impl FnOnce() -> SourceError<A::Error, Infallible>,
    ) {
        if let Some(capture) = self.typed_failure {
            capture.retain_failure(self.failure, error, SourceError::from);
        } else {
            self.retain_failure(error());
        }
    }
}

impl<'workspace, 'resources, A: ResourceAdmission + ?Sized, Residency>
    ChargedPass<'_, 'workspace, 'resources, A, Residency>
{
    fn refuse(&self, error: A::Error) -> ScratchRefusal {
        self.retain_failure(SourceError::Admission {
            offset: self.offset,
            source: error,
        });
        ScratchRefusal
    }

    /// Reserves a codec-owned frame under the same original source scratch policy.
    pub(super) fn reserve_local(
        &self,
        bytes: u64,
    ) -> Option<MemoryReservation<'workspace, 'resources, A>> {
        let mut account = self;
        self.memory
            .reserve_source_scratch_with_failure(bytes, &mut account, |account, source| {
                account.refuse(source);
            })
    }

    fn refuse_diagnostic(&self, error: crate::codec::DiagnosticPreparationError<A::Error>) {
        self.retain_failure(SourceError::DiagnosticPreparation {
            offset: self.offset,
            source: error,
        });
    }

    fn refuse_scratch(&self, error: crate::codec::ScratchReservationError<A::Error>) {
        match error {
            crate::codec::ScratchReservationError::Admission(source) => {
                self.refuse(source);
            }
            source => self.retain_failure(SourceError::ScratchPreparation {
                offset: self.offset,
                source,
            }),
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

    fn retain_failure(&self, error: SourceError<A::Error, Infallible>) {
        if self.failure.borrow().is_some()
            || self
                .typed_failure
                .is_some_and(|capture| !matches!(capture.capture(), Ok(true)))
        {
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

impl<A: ResourceAdmission + ?Sized, Residency> fmt::Debug
    for ChargedPass<'_, '_, '_, A, Residency>
{
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ChargedPass")
            .field("offset", &self.offset)
            .finish_non_exhaustive()
    }
}

impl<A: ResourceAdmission + ?Sized, Residency> Drop for ChargedPass<'_, '_, '_, A, Residency> {
    fn drop(&mut self) {
        self.memory.reclaim_shared();
    }
}

impl<A: ResourceAdmission + ?Sized, Residency> ScratchAccount
    for ChargedPass<'_, '_, '_, A, Residency>
{
    fn checkpoint(&self) -> ControlFlow<()> {
        self.checkpoint_at(SourcePosition::new(self.offset))
    }

    fn checkpoint_at(&self, position: SourcePosition) -> ControlFlow<()> {
        if matches!(self.local_source_checkpoint(), Some(ControlFlow::Break(()))) {
            return ControlFlow::Break(());
        }
        self.checkpoint
            .map_or(ControlFlow::Continue(()), |check| check(position.value()))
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

    fn supports_nested_local_scratch(&self) -> bool {
        true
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

    fn accepts_local_publication_loan(&self) -> bool {
        self.memory.admission().shares_live_and_source_admission()
    }

    fn with_lent_local_scratch_phases(
        &self,
        resident: u64,
        after_admission: u64,
        loan: &SourcePublicationLoan<'_>,
        resume: &mut dyn FnMut(),
    ) -> Result<(), ScratchRefusal> {
        crate::codec::scratch_reservation::with_lent_local_phases(
            self.memory,
            resident,
            after_admission,
            &mut &*self,
            Self::select_scratch,
            loan,
            resume,
        )
    }

    fn can_retire_local_preparation(&self) -> bool {
        true
    }

    fn can_reuse_local_comparison(&self) -> bool {
        self.memory.admission().shares_live_and_source_admission()
    }

    fn can_share_local_acquisition(&self) -> bool {
        self.memory.admission().shares_live_and_source_admission()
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
        let mut state = self;
        crate::codec::diagnostic_preparation::finalize(
            self.memory,
            owner,
            &mut state,
            |account, source| {
                account.refuse_diagnostic(source);
            },
        )
    }

    fn prepare_diagnostic(
        &self,
        count: u64,
        element_size: u64,
    ) -> Result<Option<precision_wire_model::SourceDiagnosticParts>, ScratchRefusal> {
        let mut state = self;
        crate::codec::diagnostic_preparation::prepare_with_bootstrap(
            self.memory,
            count,
            element_size,
            &mut state,
            |account, source| account.refuse_diagnostic(source),
            Self::scratch_checkpoint,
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
            "source release exceeds owned reservation",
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
            "source release exceeds owned reservation",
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
        unreachable!("source scratch uses managed receipts");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use precision_resource_bounds::{ResourceBound, ResourceBoundError, ResourceBounds};

    #[test]
    fn checkpoint_retains_the_selected_source_occurrence() {
        use std::cell::Cell;

        use precision_wire_model::SourceContext;

        let field_offset = 7;
        let member_offset = 23;
        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let failure = RefCell::new(None);
        let observed = Cell::new(None);
        let check = |offset| {
            observed.set(Some(offset));
            if offset == member_offset {
                ControlFlow::Break(())
            } else {
                ControlFlow::Continue(())
            }
        };
        let ControlFlow::Continue(account) =
            ChargedPass::new(&memory, field_offset, &failure, None, Some(&check)).unwrap()
        else {
            panic!("unexpected source stop")
        };
        let context = SourceContext::charged(&account);
        assert_eq!(context.checkpoint().unwrap(), ControlFlow::Continue(()));
        assert_eq!(observed.get(), Some(field_offset));
        assert_eq!(
            context
                .checkpoint_at(SourcePosition::new(member_offset))
                .unwrap(),
            ControlFlow::Break(())
        );
        assert_eq!(observed.get(), Some(member_offset));
        drop(account);
        assert_eq!(memory.retained_bytes(), 0);
    }

    #[test]
    fn account_state_requires_its_exact_residency_before_construction() {
        let bytes = size_of::<ChargedPass<'_, '_, '_, ResourceBounds>>() as u64;
        let refused = ResourceBounds::builder()
            .pass_memory_bytes(bytes - 1)
            .build();
        let memory = ScopedMemory::new(&refused);
        let failure = RefCell::new(None);
        assert!(
            matches!(ChargedPass::new(&memory, 7, &failure, None, None), Err(SourceError::Admission {
            offset: 7,
            source: ResourceBoundError::LimitReached { bound: ResourceBound::PassMemory, limit, attempted }
        }) if limit == bytes - 1 && attempted == bytes)
        );
        assert_eq!(memory.retained_bytes(), 0);
        let bounds = ResourceBounds::builder().pass_memory_bytes(bytes).build();
        let memory = ScopedMemory::new(&bounds);
        let ControlFlow::Continue(account) =
            ChargedPass::new(&memory, 7, &failure, None, None).unwrap()
        else {
            panic!("unexpected source stop");
        };
        assert_eq!(memory.retained_bytes(), bytes);
        drop(account);
        assert_eq!(memory.retained_bytes(), 0);
    }

    #[test]
    fn prepared_source_diagnostic_keeps_the_original_account_after_pass_drop() {
        use precision_wire_model::{
            SourceDiagnosticFinalizationError, SourceDiagnosticPreparation,
            SourceDiagnosticPreparationError,
        };

        #[expect(
            clippy::unnecessary_wraps,
            reason = "the signature of a diagnostic traversal"
        )]
        fn finalize(
            _: &mut std::io::Error,
            _: &mut precision_wire_model::SourceDiagnosticVisitor<'_>,
        ) -> Result<ControlFlow<()>, SourceDiagnosticFinalizationError> {
            Ok(ControlFlow::Continue(()))
        }
        fn select(
            slot: &mut Option<SourceDiagnosticPreparationError>,
            source: SourceDiagnosticPreparationError,
        ) {
            *slot = Some(source);
        }
        fn check(_: &mut Option<SourceDiagnosticPreparationError>) -> ControlFlow<()> {
            precision_wire_model::projection_checkpoint().unwrap()
        }

        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let sibling = memory.reserve(4).unwrap();
        let result = precision_wire_model::with_typed_failure_scope(|capture| {
            let failure = RefCell::new(None);
            let ControlFlow::Continue(account) =
                ChargedPass::new(&memory, 7, &failure, Some(capture), None).unwrap()
            else {
                panic!("unexpected pass stop");
            };
            let bootstrap = memory
                .reserve(
                    SourceDiagnosticPreparation::<std::io::Error>::bootstrap_bytes::<
                        Option<SourceDiagnosticPreparationError>,
                    >()
                    .unwrap(),
                )
                .unwrap();
            let mut selected = None;
            let prepared = SourceDiagnosticPreparation::<std::io::Error>::prepare_with(
                &precision_wire_model::SourceContext::charged(&account),
                finalize,
                &mut selected,
                select,
                check,
            )
            .expect("source diagnostic preparation");
            // TODO: Admit backing initialization and return transfer under this workspace.
            let mut cause = prepared.retain(std::io::Error::from(std::io::ErrorKind::InvalidData));
            // TODO: Admit traversal state and the retained lease destination.
            let mut lease = None;
            assert!(matches!(
                cause.visit_diagnostics(&mut |owner| {
                    lease = Some(owner);
                    Ok(ControlFlow::Continue(()))
                }),
                Ok(ControlFlow::Continue(()))
            ));
            assert!(selected.is_none());
            assert!(failure.borrow().is_none());
            drop(bootstrap);
            drop(account);
            let retained_with_lease = memory.retained_bytes();
            assert!(retained_with_lease > 4);
            drop(cause);
            assert_eq!(memory.retained_bytes(), retained_with_lease);
            drop(lease);
            assert_eq!(memory.retained_bytes(), 4);
            Ok::<_, std::io::Error>(())
        });
        assert!(result.is_ok());
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
    }

    #[test]
    fn equal_source_grants_retire_independently_from_the_original_workspace() {
        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let sibling = memory.reserve(4).unwrap();
        let failure = RefCell::new(None);
        let ControlFlow::Continue(account) =
            ChargedPass::new(&memory, 7, &failure, None, None).unwrap()
        else {
            panic!("unexpected pass stop");
        };
        let context = precision_wire_model::SourceContext::charged(&account);
        let first = context.reserve(1, 8).unwrap();
        let second = context.reserve(1, 8).unwrap();
        let both = memory.retained_bytes();
        drop(first);
        let one = memory.retained_bytes();
        assert!(one < both);
        drop(second);
        assert!(memory.retained_bytes() < one);
        assert!(failure.borrow().is_none());
        drop(account);
        assert_eq!(memory.retained_bytes(), 4);
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
    }
}
