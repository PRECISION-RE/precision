use std::cell::Cell;

use super::diagnostic_continuation_state::DiagnosticContinuationState;

use super::{
    DetachedMemoryReservation, PreparedDiagnosticRetention, ResourceRun, ResourceRunError,
    ResourceUsage,
};

/// Original diagnostic reservations held exclusively for one output decision.
#[derive(Debug)]
pub struct DiagnosticReservations<'batch, 'owner> {
    pub(super) reservations: &'batch mut [&'owner mut DetachedMemoryReservation],
    pub(super) state: &'batch Cell<DiagnosticContinuationState>,
}

/// Continues through the final output decision under the original diagnostic authority.
pub type DiagnosticContinuation<'call> = dyn FnMut(&mut PreparedDiagnosticRetention<'_>) + 'call;

impl DiagnosticReservations<'_, '_> {
    /// Authorizes release-only custody in the final result.
    pub fn continue_live(self, resume: &mut DiagnosticContinuation<'_>) {
        resume(&mut PreparedDiagnosticRetention {
            registered: false,
            state: self.state,
        });
    }

    pub(super) fn continue_registered(
        self,
        requester: &ResourceRun,
        usage: &ResourceUsage,
        enclosing: Option<&ResourceRun>,
        context: Option<&ResourceRun>,
        resume: &mut DiagnosticContinuation<'_>,
    ) -> Result<(), ResourceRunError> {
        usage.validate_composite_execution(requester, enclosing, context)?;
        for detached in self.reservations.iter_mut() {
            let Some(registration) = detached.registration.as_mut() else {
                return Err(requester.account_mismatch());
            };
            if !registration.belongs_to_composite(requester, enclosing, context, usage) {
                return Err(requester.account_mismatch());
            }
            registration.validate_seal()?;
        }
        resume(&mut PreparedDiagnosticRetention {
            registered: true,
            state: self.state,
        });
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use crate::{
        BoundDeclarations, BoundRole, DiagnosticContinuation, DiagnosticReservations,
        DiagnosticRetentionError, LiveMemoryReservation, ResourceAdmission, ResourceBound,
        ResourceBoundError, ResourceBounds, ResourceRun, ResourceRunError, RootResourceScope,
        ScopedMemory,
    };

    #[test]
    fn diagnostic_retention_seals_exact_live_owners_in_the_original_workspace() {
        let bounds = ResourceBounds::default();
        let declarations: BoundDeclarations = [(ResourceBound::PassMemory, BoundRole::Attestation)]
            .into_iter()
            .collect();
        let (scope, _frame, temporary) =
            RootResourceScope::new(&bounds, &declarations, size_of::<RootResourceScope>(), 0)
                .unwrap();
        drop(temporary);
        let run = scope.owner().resources();
        let usage = scope.memory();
        let memory = ScopedMemory::new(&run);
        let sibling = memory.reserve(4).unwrap();
        let mut first = memory.reserve(3).unwrap().detach().unwrap();
        let mut second = memory.reserve(5).unwrap().detach().unwrap();
        let foreign = ScopedMemory::new(&run);
        assert!(matches!(
            foreign.prepare_diagnostic_retention(&mut [&mut first], &mut |_| panic!(
                "foreign request continued"
            )),
            Err(DiagnosticRetentionError::WorkspaceMismatch)
        ));
        let before = {
            let state = usage.lock();
            (state.retained, state.live)
        };
        memory
            .prepare_diagnostic_retention(&mut [&mut first, &mut second], &mut |_| {
                let state = usage.lock();
                assert_eq!((state.retained, state.live), before);
            })
            .unwrap();
        {
            let state = usage.lock();
            assert_eq!((state.retained, state.live), before);
        }
        memory
            .prepare_diagnostic_retention(&mut [&mut first, &mut second], &mut |prepared| {
                prepared.seal();
                prepared.seal();
                let state = usage.lock();
                assert_eq!((state.retained, state.live), before);
            })
            .unwrap();
        {
            let state = usage.lock();
            assert_eq!((state.retained, state.live), (before.0 + 8, before.1 - 8));
        }
        assert_eq!(memory.retained_bytes(), 4);
        drop(first);
        drop(second);
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
    }

    #[test]
    fn prepared_output_keeps_registered_diagnostics_live_until_common_acceptance() {
        let bounds = ResourceBounds::default();
        let declarations: BoundDeclarations = [(ResourceBound::PassMemory, BoundRole::Attestation)]
            .into_iter()
            .collect();
        for deliver in [false, true] {
            let (scope, _frame, temporary) =
                RootResourceScope::new(&bounds, &declarations, size_of::<RootResourceScope>(), 0)
                    .unwrap();
            drop(temporary);
            let run = scope.owner().resources();
            let usage = scope.memory();
            let memory = ScopedMemory::new(&run);
            let baseline = usage.lock().retained;
            let sibling = memory.reserve(4).unwrap();
            let mut first = memory.reserve(3).unwrap().detach().unwrap();
            let mut second = memory.reserve(5).unwrap().detach().unwrap();
            let first_batch = memory
                .prepare_pending_diagnostic_retention(&mut [&mut first], &mut |permit| {
                    permit.seal();
                })
                .unwrap();
            assert_eq!(usage.lock().retained, baseline);
            let second_batch = memory
                .prepare_pending_diagnostic_retention(&mut [&mut second], &mut |permit| {
                    permit.seal();
                })
                .unwrap();
            assert_eq!(usage.lock().retained, baseline);
            assert!(memory.retained_bytes() >= 12);
            if deliver {
                first_batch.seal();
                second_batch.seal();
            } else {
                drop(first_batch);
                drop(second_batch);
            }
            assert_eq!(
                usage.lock().retained,
                baseline + if deliver { 8 } else { 0 }
            );
            assert_eq!(memory.retained_bytes(), 4);
            drop(first);
            drop(second);
            drop(sibling);
            assert_eq!(memory.retained_bytes(), 0);
        }
    }

    #[test]
    #[expect(
        clippy::too_many_lines,
        reason = "one scenario walked step by step, its order being what it checks"
    )]
    fn diagnostic_retention_seals_only_inside_the_selected_receiver() {
        use std::cell::Cell;

        struct Provider {
            run: ResourceRun,
            skip_receiver: Cell<bool>,
            panic_after_receiver: Cell<bool>,
            catch_receiver: Cell<bool>,
        }

        impl ResourceAdmission for Provider {
            type Error = ResourceRunError;

            type Registration = Option<LiveMemoryReservation>;
            fn resource_refusal(&self, source: ResourceBoundError) -> Self::Error {
                self.run.resource_refusal(source)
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
                self.run
                    .admit_live_memory(current, additional, registration)
            }

            fn admit_source_scratch(
                &self,
                current: u64,
                additional: u64,
                registration: &mut Option<LiveMemoryReservation>,
            ) -> Result<(), Self::Error> {
                self.run
                    .admit_source_scratch(current, additional, registration)
            }

            fn prepare_diagnostic_retention(
                &self,
                reservations: DiagnosticReservations<'_, '_>,
                resume: &mut DiagnosticContinuation<'_>,
            ) -> Result<(), Self::Error> {
                if self.skip_receiver.get() {
                    return Ok(());
                }
                self.run
                    .prepare_diagnostic_retention(reservations, &mut |prepared| {
                        prepared.seal();
                        if self.catch_receiver.get() {
                            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                                resume(prepared);
                            }));
                        } else {
                            resume(prepared);
                        }
                        prepared.seal();
                    })?;
                assert!(
                    !self.panic_after_receiver.get(),
                    "provider unwinds after the receiver"
                );
                Err(ResourceRunError::MemoryAccountMismatch)
            }
        }

        let declarations: BoundDeclarations = [(ResourceBound::PassMemory, BoundRole::Attestation)]
            .into_iter()
            .collect();
        let (scope, _frame, temporary) = RootResourceScope::new(
            &ResourceBounds::default(),
            &declarations,
            size_of::<RootResourceScope>(),
            0,
        )
        .unwrap();
        drop(temporary);
        let provider = Provider {
            run: scope.owner().resources(),
            skip_receiver: Cell::new(true),
            panic_after_receiver: Cell::new(false),
            catch_receiver: Cell::new(false),
        };
        let memory = ScopedMemory::new(&provider);
        let usage = scope.memory();
        let mut reserved = memory.reserve(5).unwrap().detach().unwrap();
        assert!(matches!(
            memory.prepare_diagnostic_retention(&mut [&mut reserved], &mut |_| panic!(
                "provider skipped the receiver"
            )),
            Err(DiagnosticRetentionError::Unreported)
        ));
        provider.skip_receiver.set(false);
        let before = {
            let state = usage.lock();
            (state.retained, state.live)
        };
        memory
            .prepare_diagnostic_retention(&mut [&mut reserved], &mut |_| {
                let state = usage.lock();
                assert_eq!((state.retained, state.live), before);
            })
            .unwrap();
        {
            let state = usage.lock();
            assert_eq!((state.retained, state.live), before);
        }
        provider.panic_after_receiver.set(true);
        let unwind = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            memory
                .prepare_diagnostic_retention(&mut [&mut reserved], &mut |prepared| prepared.seal())
        }));
        assert!(unwind.is_err());
        {
            let state = usage.lock();
            assert_eq!((state.retained, state.live), before);
        }
        provider.panic_after_receiver.set(false);
        provider.catch_receiver.set(true);
        let refused = memory.prepare_diagnostic_retention(&mut [&mut reserved], &mut |prepared| {
            prepared.seal();
            panic!("receiver unwinds after selecting finality");
        });
        assert!(matches!(refused, Err(DiagnosticRetentionError::Aborted)));
        {
            let state = usage.lock();
            assert_eq!((state.retained, state.live), before);
        }
        provider.catch_receiver.set(false);
        memory
            .prepare_diagnostic_retention(&mut [&mut reserved], &mut |prepared| {
                prepared.seal();
                let state = usage.lock();
                assert_eq!((state.retained, state.live), before);
            })
            .unwrap();
        {
            let state = usage.lock();
            assert_eq!((state.retained, state.live), (before.0 + 5, before.1 - 5));
        }
        assert_eq!(memory.retained_bytes(), 0);
    }
}
