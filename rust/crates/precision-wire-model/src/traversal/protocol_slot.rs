use crate::ScratchRefusal;
use crate::traversal::root_scope::{Located, RootFault, record_located};
use std::ops::ControlFlow;

/// One retained traversal role, including its original admission token.
#[derive(bon::Builder)]
#[builder(start_fn(vis = ""), builder_type(vis = ""))]
pub(crate) struct ProtocolSlot<Value, Grant> {
    pub(crate) value: Value,
    #[builder(name = grant)]
    _grant: Grant,
}

impl<Value, Grant> ProtocolSlot<Value, Grant> {
    /// Ends the value's borrows while keeping its admission live for terminal selection.
    pub(crate) fn retire_value(self) -> Grant {
        let Self {
            value,
            _grant: grant,
        } = self;
        drop(value);
        grant
    }

    pub(crate) fn new_checked(
        admit: &impl Fn(u64) -> Result<Grant, ScratchRefusal>,
        make: impl FnOnce() -> Value,
    ) -> Result<ControlFlow<(), Self>, Located> {
        Self::new_checked_for(admit, make)
    }

    pub(crate) fn new_checked_for<Fault: RootFault>(
        admit: &impl Fn(u64) -> Result<Grant, ScratchRefusal>,
        make: impl FnOnce() -> Value,
    ) -> Result<ControlFlow<(), Self>, Fault> {
        let slot = Self::new_for::<Fault>(admit, make);
        if Fault::checkpoint()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        slot.map(ControlFlow::Continue)
    }

    fn new_for<Fault: RootFault>(
        admit: &impl Fn(u64) -> Result<Grant, ScratchRefusal>,
        make: impl FnOnce() -> Value,
    ) -> Result<Self, Fault> {
        let bytes =
            crate::checked_workspace_size(0, &[size_of::<Self>()]).map_err(Fault::record)?;
        let grant = admit(bytes).map_err(|source| Fault::record(source.into()))?;
        Ok(Self::builder().value(make()).grant(grant).build())
    }
}

impl<'account, Value> ProtocolSlot<Value, crate::ScratchGrant<'account>> {
    /// Constructs an already classified callback and returns only its resident slot.
    ///
    /// The caller accounts for the constructor arguments and receiving slot.
    #[expect(
        clippy::expect_used,
        reason = "a caller supplies one input for each handoff"
    )]
    pub(crate) fn new_checked_in_with_handoff<State>(
        context: &crate::SourceContext<'account>,
        input: &mut Option<State>,
        constructor: fn(State) -> Value,
    ) -> Result<
        ControlFlow<(), super::protocol_slot_resident::ProtocolSlotResident<'account, Value>>,
        Located,
    > {
        use super::protocol_slot_resident::ProtocolSlotResident;
        use super::root_scope::RootScope;

        if crate::traversal::projection_checkpoint_located()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let _scope = RootScope::enter();
        let handoff_bytes = crate::checked_workspace_size(
            0,
            &[
                size_of::<(
                    &crate::SourceContext<'_>,
                    &mut Option<State>,
                    fn(State) -> Value,
                )>(),
                size_of::<State>(),
                size_of::<Result<ControlFlow<(), ProtocolSlotResident<'account, Value>>, Located>>(
                ),
                size_of::<Result<ControlFlow<(), crate::ScratchGrant<'account>>, Located>>(),
                size_of::<crate::ScratchGrant<'account>>(),
            ],
        )
        .map_err(record_located)?;
        let ControlFlow::Continue(handoff) = reserve_checked_workspace(context, handoff_bytes)?
        else {
            return Ok(ControlFlow::Break(()));
        };
        let state = input.take().expect("the handoff owns one callback input");
        let resident_scope = RootScope::enter();
        let construction_bytes = crate::checked_workspace_size(
            0,
            &[
                size_of::<State>(),
                size_of::<Value>(),
                size_of::<Self>(),
                size_of::<Result<crate::ScratchGrant<'account>, ScratchRefusal>>(),
                size_of::<crate::ScratchGrant<'account>>(),
                size_of::<Result<ControlFlow<()>, Located>>(),
            ],
        )
        .map_err(record_located)?;
        let ControlFlow::Continue(construction) =
            reserve_checked_workspace(context, construction_bytes)?
        else {
            return Ok(ControlFlow::Break(()));
        };
        let resident_bytes =
            crate::checked_workspace_size(0, &[size_of::<ProtocolSlotResident<'account, Value>>()])
                .map_err(record_located)?;
        let ControlFlow::Continue(grant) = reserve_checked_workspace(context, resident_bytes)?
        else {
            return Ok(ControlFlow::Break(()));
        };
        let value = constructor(state);
        if crate::traversal::projection_checkpoint_located()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let slot = Self::builder().value(value).grant(grant).build();
        let resident = ProtocolSlotResident::new(slot, resident_scope);
        drop(construction);
        if crate::traversal::projection_checkpoint_located()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        drop(handoff);
        if crate::traversal::projection_checkpoint_located()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        Ok(ControlFlow::Continue(resident))
    }

    /// The caller admits the constructor inputs and receiving storage before this operation.
    pub(crate) fn new_checked_in_from_state_transfer<State>(
        context: &crate::SourceContext<'account>,
        additional_bytes: usize,
        state: State,
        constructor: fn(State) -> Value,
    ) -> Result<
        ControlFlow<(), super::protocol_slot_transfer::ProtocolSlotTransfer<'account, Value>>,
        Located,
    > {
        use super::protocol_slot_transfer::ProtocolSlotTransfer;

        if crate::traversal::projection_checkpoint_located()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let scope = crate::traversal::root_scope::RootScope::enter();
        let resident_scope = crate::traversal::root_scope::RootScope::enter();
        let construction_bytes = crate::checked_workspace_size(
            0,
            &[
                size_of::<ProtocolSlotTransfer<'account, Value>>(),
                size_of::<Result<ControlFlow<(), ProtocolSlotTransfer<'account, Value>>, Located>>(
                ),
                size_of::<super::protocol_slot_resident::ProtocolSlotResident<'account, Value>>(),
                size_of::<crate::ScratchGrant<'account>>(),
            ],
        )
        .map_err(record_located)?;
        let ControlFlow::Continue(construction) =
            reserve_checked_workspace(context, construction_bytes)?
        else {
            return Ok(ControlFlow::Break(()));
        };
        let resident_bytes = crate::checked_workspace_size(
            0,
            &[
                size_of::<super::protocol_slot_resident::ProtocolSlotResident<'account, Value>>(),
                additional_bytes,
            ],
        )
        .map_err(record_located)?;
        let ControlFlow::Continue(grant) = reserve_checked_workspace(context, resident_bytes)?
        else {
            return Ok(ControlFlow::Break(()));
        };
        let value = constructor(state);
        if crate::traversal::projection_checkpoint_located()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let slot = Self::builder().value(value).grant(grant).build();
        let resident =
            super::protocol_slot_resident::ProtocolSlotResident::new(slot, resident_scope);
        Ok(ControlFlow::Continue(ProtocolSlotTransfer {
            construction: Some(construction),
            resident,
            scope,
        }))
    }
}

pub(super) fn reserve_checked_workspace<'account>(
    context: &crate::SourceContext<'account>,
    bytes: u64,
) -> Result<ControlFlow<(), crate::ScratchGrant<'account>>, Located> {
    checked_reservation(context.reserve(1, bytes))
}

pub(super) fn reserve_checked_scoped_workspace<'account>(
    context: &crate::SourceContext<'account>,
    bytes: u64,
) -> Result<ControlFlow<(), crate::ScopedSourceScratchReceipt<'account>>, Located> {
    checked_reservation(context.reserve_scoped(1, bytes))
}

fn checked_reservation<Grant>(
    attempt: Result<Grant, ScratchRefusal>,
) -> Result<ControlFlow<(), Grant>, Located> {
    let grant = attempt.map_err(|source| record_located(source.into()));
    if crate::traversal::projection_checkpoint_located()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    Ok(ControlFlow::Continue(grant?))
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::ProtocolSlot;
    use crate::source::test_support::LimitedScratchAccount;
    use crate::{ScratchGrant, SourceContext};
    use std::ops::ControlFlow;

    #[test]
    fn refused_slot_construction_drops_its_input_under_the_original_handoff() {
        use crate::{
            ProjectionError, ReleaseToken, ScratchAccount, ScratchRefusal, SourceScratchReceipt,
        };

        #[derive(Debug)]
        struct RefusingAccount {
            refused_attempt: usize,
            attempts: Cell<usize>,
            held: Cell<u64>,
            handoff: Cell<u64>,
            held_at_input_drop: Cell<Option<u64>>,
        }

        impl ScratchAccount for RefusingAccount {
            fn reserve(
                &self,
                count: u64,
                size: u64,
            ) -> Result<SourceScratchReceipt, ScratchRefusal> {
                let attempt = self.attempts.get() + 1;
                self.attempts.set(attempt);
                if attempt == self.refused_attempt {
                    return Err(ScratchRefusal);
                }
                let charge = count * size;
                if attempt == 1 {
                    self.handoff.set(charge);
                }
                self.held.set(self.held.get() + charge);
                Ok(SourceScratchReceipt::raw())
            }

            fn release(&self, _: ReleaseToken, count: u64, size: u64) {
                self.held.set(self.held.get() - count * size);
            }

            fn admit_entries(&self, _: u64) -> Result<(), ScratchRefusal> {
                Ok(())
            }
        }

        struct Input<'test>(&'test RefusingAccount);

        impl Drop for Input<'_> {
            fn drop(&mut self) {
                self.0.held_at_input_drop.set(Some(self.0.held.get()));
            }
        }

        for refused_attempt in [2, 3] {
            let account = RefusingAccount {
                refused_attempt,
                attempts: Cell::new(0),
                held: Cell::new(0),
                handoff: Cell::new(0),
                held_at_input_drop: Cell::new(None),
            };
            let context = SourceContext::charged(&account);
            let mut input = Some(Input(&account));
            let result = ProtocolSlot::<(), ScratchGrant<'_>>::new_checked_in_with_handoff(
                &context,
                &mut input,
                |_| panic!("the constructor runs despite a refused reservation"),
            );
            assert!(matches!(
                result,
                Err(crate::traversal::root_scope::Located {
                    cause: ProjectionError::Scratch(_),
                    ..
                })
            ));
            assert_eq!(
                account.held_at_input_drop.get(),
                Some(account.handoff.get())
            );
            assert_eq!(account.held.get(), 0);
        }
    }

    fn construct_callback(effects: &Cell<usize>) -> usize {
        effects.set(effects.get() + 1);
        1
    }

    fn transfer_bootstrap_bytes() -> usize {
        use crate::traversal::protocol_slot_transfer::ProtocolSlotTransfer;
        use crate::traversal::root_scope::Located;

        size_of::<Result<ControlFlow<(), ProtocolSlotTransfer<'_, usize>>, Located>>()
            + size_of::<Result<ScratchGrant<'_>, crate::ScratchRefusal>>()
            + size_of::<ScratchGrant<'_>>()
            + size_of::<Option<ScratchGrant<'_>>>()
            + size_of::<Option<ScratchGrant<'_>>>()
            + size_of::<Result<ControlFlow<()>, Located>>()
            + size_of::<Result<ControlFlow<()>, Located>>()
            + size_of::<fn(&Cell<usize>) -> usize>()
            + size_of::<&Cell<usize>>()
            + size_of::<&Cell<usize>>()
            + size_of::<Result<ControlFlow<()>, crate::ProjectionError>>()
    }

    #[test]
    #[cfg(target_pointer_width = "64")]
    fn unrepresentable_resident_workspace_precedes_constructor_effects() {
        let account = LimitedScratchAccount::new(u64::MAX);
        let context = SourceContext::charged(&account);
        let sibling = context.reserve(1, 1).unwrap();
        let effects = Cell::new(0);
        let outcome = ProtocolSlot::new_checked_in_from_state_transfer(
            &context,
            usize::MAX,
            &effects,
            construct_callback,
        );
        assert!(matches!(
            outcome,
            Err(crate::traversal::root_scope::Located {
                cause: crate::ProjectionError::WorkspaceSizeOverflow,
                ..
            })
        ));
        assert_eq!(effects.get(), 0);
        assert_eq!(account.retained(), 1);
        drop(sibling);
        assert_eq!(account.retained(), 0);
    }

    #[test]
    #[cfg(target_pointer_width = "64")]
    fn workspace_overflow_precedes_the_construction_release_stop() {
        use crate::{ReleaseToken, ScratchAccount, ScratchRefusal, TypedFailureCapture};

        #[derive(Debug, bon::Builder)]
        #[builder(start_fn(vis = ""), builder_type(vis = ""))]
        struct ReleaseStop<'scope> {
            capture: &'scope TypedFailureCapture,
            #[builder(default)]
            attempted: Cell<Option<Result<bool, crate::ProjectionError>>>,
        }
        impl ScratchAccount for ReleaseStop<'_> {
            fn reserve(
                &self,
                _: u64,
                _: u64,
            ) -> Result<crate::SourceScratchReceipt, ScratchRefusal> {
                Ok(crate::SourceScratchReceipt::raw())
            }
            fn release(&self, _: ReleaseToken, _: u64, _: u64) {
                self.attempted.set(Some(self.capture.capture()));
            }
            fn admit_entries(&self, _: u64) -> Result<(), ScratchRefusal> {
                Ok(())
            }
        }

        let result = crate::with_typed_failure_scope(|capture| {
            let account = ReleaseStop::builder().capture(capture).build();
            let context = SourceContext::charged(&account);
            let effects = Cell::new(0);
            let outcome = ProtocolSlot::new_checked_in_from_state_transfer(
                &context,
                usize::MAX,
                &effects,
                construct_callback,
            );
            assert!(matches!(
                outcome,
                Err(crate::traversal::root_scope::Located {
                    cause: crate::ProjectionError::WorkspaceSizeOverflow,
                    ..
                })
            ));
            assert_eq!(
                account.attempted.get(),
                Some(Err(crate::ProjectionError::WorkspaceSizeOverflow))
            );
            assert_eq!(effects.get(), 0);
            Ok::<(), std::io::Error>(())
        });
        assert!(result.is_ok());
    }

    #[test]
    fn completed_slot_retires_its_construction_carrier_after_handoff() {
        let account = LimitedScratchAccount::new(u64::MAX);
        let context = SourceContext::charged(&account);
        let sibling = context.reserve(1, 1).unwrap();
        let effects = Cell::new(0);
        let bootstrap_bytes = transfer_bootstrap_bytes();
        let bootstrap = context.reserve(1, bootstrap_bytes as u64).unwrap();
        let ControlFlow::Continue(mut transfer) = ProtocolSlot::new_checked_in_from_state_transfer(
            &context,
            0,
            &effects,
            construct_callback,
        )
        .unwrap() else {
            panic!("unexpected constructor stop");
        };
        assert!(transfer.finish_construction().unwrap().is_continue());
        drop(bootstrap);
        assert!(crate::projection_checkpoint().unwrap().is_continue());
        assert_eq!(effects.get(), 1);
        assert_eq!(transfer.resident.slot.value, 1);
        assert_eq!(
            account.retained(),
            1 + size_of::<crate::traversal::protocol_slot_resident::ProtocolSlotResident<'_, usize>>(
            ) as u64
        );
        drop(transfer);
        assert_eq!(account.retained(), 1);
        drop(sibling);
        assert_eq!(account.retained(), 0);
    }

    #[test]
    fn construction_release_stop_precedes_use_of_the_resident_slot() {
        use crate::{ReleaseToken, ScratchAccount, ScratchRefusal, TypedFailureBoundaryError};

        #[derive(Debug)]
        struct ReleaseStop<'scope> {
            capture: &'scope crate::TypedFailureCapture,
            armed: Cell<bool>,
            retained: Cell<u64>,
        }
        impl ScratchAccount for ReleaseStop<'_> {
            fn reserve(
                &self,
                count: u64,
                size: u64,
            ) -> Result<crate::SourceScratchReceipt, ScratchRefusal> {
                let bytes = count.checked_mul(size).ok_or(ScratchRefusal)?;
                self.retained.set(
                    self.retained
                        .get()
                        .checked_add(bytes)
                        .ok_or(ScratchRefusal)?,
                );
                Ok(crate::SourceScratchReceipt::raw())
            }
            fn release(&self, _: ReleaseToken, count: u64, size: u64) {
                self.retained.set(self.retained.get() - count * size);
                if self.armed.replace(false) {
                    assert_eq!(self.capture.capture(), Ok(true));
                }
            }
            fn admit_entries(&self, _: u64) -> Result<(), ScratchRefusal> {
                Ok(())
            }
        }

        let used = Cell::new(false);
        let result = crate::with_typed_failure_scope(|capture| {
            let account = ReleaseStop {
                capture,
                armed: Cell::new(false),
                retained: Cell::new(0),
            };
            let context = SourceContext::charged(&account);
            let bootstrap_bytes = transfer_bootstrap_bytes();
            let bootstrap = context.reserve(1, bootstrap_bytes as u64).unwrap();
            let effects = Cell::new(0);
            let ControlFlow::Continue(mut transfer) =
                ProtocolSlot::new_checked_in_from_state_transfer(
                    &context,
                    0,
                    &effects,
                    construct_callback,
                )
                .unwrap()
            else {
                panic!("unexpected constructor stop");
            };
            account.armed.set(true);
            if transfer.finish_construction().unwrap().is_continue() {
                used.set(true);
                let _ = transfer.resident.slot.value;
            }
            drop(transfer.resident);
            drop(bootstrap);
            drop(transfer.scope);
            assert_eq!(account.retained.get(), 0);
            Err::<(), _>(std::io::Error::from(std::io::ErrorKind::Interrupted))
        });
        assert!(!used.get());
        assert!(
            matches!(result, Err(TypedFailureBoundaryError::Operation(source)) if source.kind() == std::io::ErrorKind::Interrupted)
        );
    }

    #[test]
    fn transfer_construction_is_admitted_before_constructor_effects() {
        use crate::traversal::protocol_slot_transfer::ProtocolSlotTransfer;
        use crate::traversal::root_scope::Located;

        type Transfer<'account> = ProtocolSlotTransfer<'account, usize>;
        let bootstrap_bytes = transfer_bootstrap_bytes();
        let construction_bytes = size_of::<Transfer<'_>>()
            + size_of::<Result<ControlFlow<(), Transfer<'_>>, Located>>()
            + size_of::<crate::traversal::protocol_slot_resident::ProtocolSlotResident<'_, usize>>(
            )
            + size_of::<ScratchGrant<'_>>();
        let resident_bytes =
            size_of::<crate::traversal::protocol_slot_resident::ProtocolSlotResident<'_, usize>>();
        let exact = (1 + bootstrap_bytes + construction_bytes + resident_bytes) as u64;
        for limit in [exact - 1, exact] {
            let account = LimitedScratchAccount::new(limit);
            let context = SourceContext::charged(&account);
            let sibling = context.reserve(1, 1).unwrap();
            let bootstrap = context.reserve(1, bootstrap_bytes as u64).unwrap();
            let effects = Cell::new(0);
            let result = ProtocolSlot::new_checked_in_from_state_transfer(
                &context,
                0,
                &effects,
                construct_callback,
            );
            let mut completed_scope = None;
            if limit < exact {
                assert!(result.is_err());
                assert_eq!(effects.get(), 0);
            } else {
                let ControlFlow::Continue(mut transfer) = result.unwrap() else {
                    panic!("unexpected constructor stop");
                };
                assert_eq!(effects.get(), 1);
                assert_eq!(transfer.resident.slot.value, 1);
                assert_eq!(account.retained(), limit);
                assert!(transfer.finish_construction().unwrap().is_continue());
                drop(transfer.resident);
                completed_scope = Some(transfer.scope);
            }
            drop(bootstrap);
            drop(completed_scope);
            assert_eq!(account.retained(), 1);
            drop(sibling);
            assert_eq!(account.retained(), 0);
        }
    }

    #[test]
    fn earlier_protocol_fault_survives_a_later_construction_release_stop() {
        use crate::{ReleaseToken, ScratchAccount, ScratchRefusal};

        #[derive(Debug)]
        struct ReleaseAttempt<'scope> {
            capture: &'scope crate::TypedFailureCapture,
            armed: Cell<bool>,
            attempted: Cell<Option<Result<bool, crate::ProjectionError>>>,
        }
        impl ScratchAccount for ReleaseAttempt<'_> {
            fn reserve(
                &self,
                _: u64,
                _: u64,
            ) -> Result<crate::SourceScratchReceipt, ScratchRefusal> {
                Ok(crate::SourceScratchReceipt::raw())
            }
            fn release(&self, _: ReleaseToken, _: u64, _: u64) {
                if self.armed.replace(false) {
                    self.attempted.set(Some(self.capture.capture()));
                }
            }
            fn admit_entries(&self, _: u64) -> Result<(), ScratchRefusal> {
                Ok(())
            }
        }

        let result = crate::with_typed_failure_scope(|capture| {
            let account = ReleaseAttempt {
                capture,
                armed: Cell::new(false),
                attempted: Cell::new(None),
            };
            let context = SourceContext::charged(&account);
            let effects = Cell::new(0);
            let bootstrap_bytes = transfer_bootstrap_bytes();
            let bootstrap = context.reserve(1, bootstrap_bytes as u64).unwrap();
            let ControlFlow::Continue(mut transfer) =
                ProtocolSlot::new_checked_in_from_state_transfer(
                    &context,
                    0,
                    &effects,
                    construct_callback,
                )
                .unwrap()
            else {
                panic!("unexpected constructor stop");
            };
            crate::traversal::root_scope::record_fault(crate::ProjectionError::ZeroRoot);
            account.armed.set(true);
            assert!(transfer.finish_construction().is_err());
            assert_eq!(
                account.attempted.get(),
                Some(Err(crate::ProjectionError::ZeroRoot))
            );
            assert_eq!(
                crate::projection_checkpoint(),
                Err(crate::ProjectionError::ZeroRoot)
            );
            drop(transfer.resident);
            drop(bootstrap);
            drop(transfer.scope);
            Ok::<(), std::convert::Infallible>(())
        });
        assert!(result.is_ok());
    }
}
