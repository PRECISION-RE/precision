use std::ops::ControlFlow;

use crate::traversal::root_scope::{Located, RootFault, RootScope, record_fault, record_located};
use crate::traversal::{Projection, ProjectionError, projection_checkpoint_located};
use crate::{ScratchRefusal, SourceContext};

use super::outcomes::RootProtocolOutcomes;
use super::state::RootProtocolState;
use crate::traversal::protocol_slot::ProtocolSlot;

pub(crate) fn root_protocol(
    produce: impl FnOnce(
        &mut dyn FnMut(&mut dyn FnMut() -> ControlFlow<()>) -> ControlFlow<()>,
    ) -> ControlFlow<()>,
) -> Result<Projection, ProjectionError> {
    match try_root_protocol::<std::convert::Infallible>(|deliver| Ok(produce(deliver)))? {
        Ok(projected) => Ok(projected),
        Err(never) => match never {},
    }
}

pub(crate) fn try_root_protocol<E>(
    produce: impl FnOnce(
        &mut dyn FnMut(&mut dyn FnMut() -> ControlFlow<()>) -> ControlFlow<()>,
    ) -> Result<ControlFlow<()>, E>,
) -> Result<Result<Projection, E>, ProjectionError> {
    try_root_protocol_with_context(None, produce)
}

/// Selects explicit original admission or the structural protocol.
pub(crate) fn try_root_protocol_with_context<E>(
    context: Option<&SourceContext<'_>>,
    produce: impl FnOnce(
        &mut dyn FnMut(&mut dyn FnMut() -> ControlFlow<()>) -> ControlFlow<()>,
    ) -> Result<ControlFlow<()>, E>,
) -> Result<Result<Projection, E>, ProjectionError> {
    let ControlFlow::Continue(reply) = super::admit_bound_projection_return::<E>(context, 0)?
    else {
        return Ok(Ok(Projection::Stopped));
    };
    let (projected, _receipt) = try_root_protocol_in_bound_return(reply, produce);
    projected
}

/// Consumes the vacant reply and returns its original receipt with the verdict.
pub(crate) fn try_root_protocol_in_bound_return<'account, E>(
    reply: super::return_admission::ProjectionReturnAdmission<'_, 'account, E>,
    produce: impl FnOnce(
        &mut dyn FnMut(&mut dyn FnMut() -> ControlFlow<()>) -> ControlFlow<()>,
    ) -> Result<ControlFlow<()>, E>,
) -> (
    Result<Result<Projection, E>, ProjectionError>,
    Option<crate::ScopedSourceScratchReceipt<'account>>,
) {
    let projected = match reply.context() {
        Some(context) => run_root_protocol(
            produce,
            &|bytes| context.reserve_scoped(1, bytes),
            reply.vacant_reply_bytes(),
        ),
        None => try_root_protocol_unadmitted(produce),
    };
    (projected, reply.into_receipt())
}

/// The caller admits the concrete root producer and receiver before calling this protocol.
pub(crate) fn run_local_node_root(
    produce: impl FnOnce(&RootProtocolState) -> ControlFlow<()>,
) -> Result<Projection, Located> {
    match run_reported_local_node_root(|state| Ok::<_, std::convert::Infallible>(produce(state)))? {
        Ok(projected) => Ok(projected),
        Err(never) => match never {},
    }
}

/// Selects the producer failure with the same local root protocol.
pub(crate) fn run_reported_local_node_root<E>(
    produce: impl FnOnce(&RootProtocolState) -> Result<ControlFlow<()>, E>,
) -> Result<Result<Projection, E>, Located> {
    if crate::traversal::projection_checkpoint_located()?.is_break() {
        return Ok(Ok(Projection::Stopped));
    }
    let state = RootProtocolState::new();
    state.finish(produce(&state))
}

/// Runs one root protocol, returning a pending or new fault with its occurrence location.
pub(crate) fn try_root_protocol_located<E>(
    produce: impl FnOnce(
        &mut dyn FnMut(&mut dyn FnMut() -> ControlFlow<()>) -> ControlFlow<()>,
    ) -> Result<ControlFlow<()>, E>,
) -> Result<Result<Projection, E>, Located> {
    try_root_protocol_unadmitted(produce)
}

fn try_root_protocol_unadmitted<E, Fault: RootFault>(
    produce: impl FnOnce(
        &mut dyn FnMut(&mut dyn FnMut() -> ControlFlow<()>) -> ControlFlow<()>,
    ) -> Result<ControlFlow<()>, E>,
) -> Result<Result<Projection, E>, Fault> {
    if Fault::checkpoint()?.is_break() {
        return Ok(Ok(Projection::Stopped));
    }
    let state = RootProtocolState::new();
    let admit = |_| Ok(());
    let produced = produce(&mut state.delivery(&admit));
    state.finish_with_fault(produced)
}

/// Runs the common protocol with its original source account.
#[cfg(test)]
fn try_root_protocol_located_in<E>(
    context: &SourceContext<'_>,
    produce: impl FnOnce(
        &mut dyn FnMut(&mut dyn FnMut() -> ControlFlow<()>) -> ControlFlow<()>,
    ) -> Result<ControlFlow<()>, E>,
) -> Result<Result<Projection, E>, Located> {
    run_root_protocol(produce, &|bytes| context.reserve_scoped(1, bytes), 0)
}

fn root_state(_: ()) -> RootProtocolState {
    RootProtocolState::new()
}

fn root_outcomes<E>(_: ()) -> RootProtocolOutcomes<E> {
    RootProtocolOutcomes::new()
}

fn admitted_root_delivery(
    state: &RootProtocolState,
) -> impl FnMut(&mut dyn FnMut() -> ControlFlow<()>) -> ControlFlow<()> + '_ {
    state.admitted_delivery()
}

fn stateful_root_frame_bytes<'state, 'account, Delivery, Constructor>(
    _: Constructor,
) -> Result<u64, ProjectionError>
where
    Constructor: FnOnce(&'state RootProtocolState) -> Delivery,
{
    type Grant<'account> = crate::ScratchGrant<'account>;
    // The driver handles one receipt at a time. The initial admission has
    // become the live frame before the first callback handoff starts.
    let receipt = size_of::<Result<ControlFlow<(), Grant<'account>>, Located>>()
        .max(size_of::<Result<Grant<'account>, ScratchRefusal>>())
        .max(size_of::<Result<Grant<'account>, Located>>());
    crate::checked_workspace_size(
        0,
        &[
            size_of::<Constructor>(),
            size_of::<RootScope>(),
            size_of::<Grant<'account>>(),
            size_of::<fn(&'state RootProtocolState) -> Delivery>(),
            receipt,
        ],
    )
}

fn admit_root_delivery_handoff<'state, 'account, Delivery>(
    context: &SourceContext<'account>,
    _: fn(&'state RootProtocolState) -> Delivery,
) -> Result<ControlFlow<(), crate::ScratchGrant<'account>>, Located> {
    crate::traversal::protocol_slot_transfer::admit_handoff::<Delivery>(context)
}

/// The caller owns producer arguments, constructor and returned result before this operation.
pub(crate) fn try_root_protocol_from_state_in<E, State, Producer>(
    context: &SourceContext<'_>,
    state: State,
    constructor: fn(State) -> Producer,
    delivery_bytes: usize,
) -> Result<Result<Projection, E>, Located>
where
    Producer: FnOnce(
        &mut dyn FnMut(&mut dyn FnMut() -> ControlFlow<()>) -> ControlFlow<()>,
    ) -> Result<ControlFlow<()>, E>,
{
    try_root_protocol_from_state_with_transfer(context, state, constructor, delivery_bytes, None)
}

#[expect(
    clippy::too_many_lines,
    reason = "one admission and the releases of its guards stay in one body, where their order reads"
)]
pub(crate) fn try_root_protocol_from_state_with_transfer<E, State, Producer>(
    context: &SourceContext<'_>,
    state: State,
    constructor: fn(State) -> Producer,
    delivery_bytes: usize,
    setup: Option<crate::ScratchGrant<'_>>,
) -> Result<Result<Projection, E>, Located>
where
    Producer: FnOnce(
        &mut dyn FnMut(&mut dyn FnMut() -> ControlFlow<()>) -> ControlFlow<()>,
    ) -> Result<ControlFlow<()>, E>,
{
    if projection_checkpoint_located()?.is_break() {
        return Ok(Ok(Projection::Stopped));
    }
    let _scope = RootScope::enter();
    let bytes = stateful_root_frame_bytes(admitted_root_delivery).map_err(record_located)?;
    let frame = context
        .reserve(1, bytes)
        .map_err(|source| record_located(source.into()));
    if projection_checkpoint_located()?.is_break() {
        return Ok(Ok(Projection::Stopped));
    }
    let frame = frame?;
    let outcome = {
        let ControlFlow::Continue(handoff) =
            crate::traversal::protocol_slot_transfer::admit_handoff::<RootProtocolState>(context)?
        else {
            return Ok(Ok(Projection::Stopped));
        };
        let ControlFlow::Continue(mut root) =
            ProtocolSlot::new_checked_in_from_state_transfer(context, 0, (), root_state)?
        else {
            return Ok(Ok(Projection::Stopped));
        };
        if root.finish_construction()?.is_break() {
            return Ok(Ok(Projection::Stopped));
        }
        drop(handoff);
        if projection_checkpoint_located()?.is_break() {
            return Ok(Ok(Projection::Stopped));
        }
        let ControlFlow::Continue(handoff) =
            crate::traversal::protocol_slot_transfer::admit_handoff::<Producer>(context)?
        else {
            return Ok(Ok(Projection::Stopped));
        };
        let ControlFlow::Continue(mut producer) =
            ProtocolSlot::new_checked_in_from_state_transfer(context, 0, state, constructor)?
        else {
            return Ok(Ok(Projection::Stopped));
        };
        if producer.finish_construction()?.is_break() {
            return Ok(Ok(Projection::Stopped));
        }
        drop(handoff);
        drop(setup);
        if projection_checkpoint_located()?.is_break() {
            return Ok(Ok(Projection::Stopped));
        }
        let outcome_bytes = RootProtocolOutcomes::<E>::transfer_bytes().map_err(record_located)?;
        let ControlFlow::Continue(handoff) =
            crate::traversal::protocol_slot_transfer::admit_handoff::<RootProtocolOutcomes<E>>(
                context,
            )?
        else {
            return Ok(Ok(Projection::Stopped));
        };
        let ControlFlow::Continue(mut outcomes) = ProtocolSlot::new_checked_in_from_state_transfer(
            context,
            outcome_bytes,
            (),
            root_outcomes::<E>,
        )?
        else {
            return Ok(Ok(Projection::Stopped));
        };
        if outcomes.finish_construction()?.is_break() {
            return Ok(Ok(Projection::Stopped));
        }
        drop(handoff);
        if projection_checkpoint_located()?.is_break() {
            return Ok(Ok(Projection::Stopped));
        }
        let ControlFlow::Continue(handoff) =
            admit_root_delivery_handoff(context, admitted_root_delivery)?
        else {
            return Ok(Ok(Projection::Stopped));
        };
        let ControlFlow::Continue(mut delivery) = ProtocolSlot::new_checked_in_from_state_transfer(
            context,
            delivery_bytes,
            &root.resident.slot.value,
            admitted_root_delivery,
        )?
        else {
            return Ok(Ok(Projection::Stopped));
        };
        if delivery.finish_construction()?.is_break() {
            return Ok(Ok(Projection::Stopped));
        }
        drop(handoff);
        if projection_checkpoint_located()?.is_break() {
            return Ok(Ok(Projection::Stopped));
        }
        let yielded = (producer.resident.slot.value)(&mut delivery.resident.slot.value);
        outcomes.resident.slot.value.produce(yielded);
        outcomes
            .resident
            .slot
            .value
            .finish(&root.resident.slot.value)
    };
    drop(frame);
    let checkpoint = projection_checkpoint_located();
    match outcome {
        Err(located) => Err(located),
        Ok(Err(source)) => Ok(Err(source)),
        Ok(Ok(projection)) => match checkpoint? {
            ControlFlow::Continue(()) => Ok(Ok(projection)),
            ControlFlow::Break(()) => Ok(Ok(Projection::Stopped)),
        },
    }
}

fn run_root_protocol<E, Grant, Fault: RootFault>(
    produce: impl FnOnce(
        &mut dyn FnMut(&mut dyn FnMut() -> ControlFlow<()>) -> ControlFlow<()>,
    ) -> Result<ControlFlow<()>, E>,
    admit: &impl Fn(u64) -> Result<Grant, ScratchRefusal>,
    vacant_reply: usize,
) -> Result<Result<Projection, E>, Fault> {
    if Fault::checkpoint()?.is_break() {
        return Ok(Ok(Projection::Stopped));
    }
    // The delivery state and its receipt have separate owners. The state
    // ends first, including its scope, when the protocol leaves.
    let bytes =
        crate::checked_workspace_size(0, &[size_of::<RootProtocolState>(), size_of::<Grant>()])
            .map_err(Fault::record)?;
    let _state_receipt = match admit(bytes).map_err(|source| Fault::record(source.into())) {
        Ok(receipt) => receipt,
        Err(source) => {
            if Fault::checkpoint()?.is_break() {
                return Ok(Ok(Projection::Stopped));
            }
            return Err(source);
        }
    };
    let state = RootProtocolState::new();
    if Fault::checkpoint()?.is_break() {
        return Ok(Ok(Projection::Stopped));
    }
    let ControlFlow::Continue(producer) =
        ProtocolSlot::new_checked_for::<Fault>(admit, || produce)?
    else {
        return Ok(Ok(Projection::Stopped));
    };
    let outcome_transfer_bytes =
        RootProtocolOutcomes::<E>::transfer_bytes_for::<Fault>().map_err(Fault::record)?;
    let producing = size_of::<Result<ControlFlow<()>, E>>();
    // The producer's result can be written before its captured arguments
    // retire. Only subsequent verdict selection can reuse that workspace.
    let selecting = outcome_transfer_bytes
        .saturating_sub(vacant_reply)
        .saturating_sub(size_of_val(&producer.value));
    let outcome_bytes =
        crate::checked_workspace_size(producing.max(selecting) as u64, &[size_of::<Grant>()])
            .map_err(Fault::record)?;
    let _outcome_receipt = match admit(outcome_bytes).map_err(|source| Fault::record(source.into()))
    {
        Ok(receipt) => receipt,
        Err(source) => {
            if Fault::checkpoint()?.is_break() {
                return Ok(Ok(Projection::Stopped));
            }
            return Err(source);
        }
    };
    if Fault::checkpoint()?.is_break() {
        return Ok(Ok(Projection::Stopped));
    }
    let ControlFlow::Continue(mut delivery) =
        ProtocolSlot::new_checked_for::<Fault>(admit, || state.delivery(admit))?
    else {
        return Ok(Ok(Projection::Stopped));
    };
    // The producer's remaining grant field stays live through protocol completion.
    let yielded = (producer.value)(&mut delivery.value);
    state.finish_with_fault(yielded)
}

pub(crate) fn child_outcome(outcome: Result<Projection, ProjectionError>) -> ControlFlow<()> {
    match outcome {
        Ok(Projection::Completed) => ControlFlow::Continue(()),
        Ok(Projection::Stopped) => ControlFlow::Break(()),
        Err(fault) => {
            record_fault(fault);
            ControlFlow::Break(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::source::test_support::LimitedScratchAccount;
    use std::cell::Cell;
    use std::convert::Infallible;

    #[test]
    fn reported_local_root_preserves_provider_and_protocol_failure_precedence() {
        {
            let _scope = RootScope::enter();
            assert!(matches!(
                run_reported_local_node_root(|_| Err(7_u8)),
                Ok(Err(7))
            ));
        }
        {
            let _scope = RootScope::enter();
            let result = run_reported_local_node_root(|root| {
                let _ = root.deliver_admitted(|| ControlFlow::Continue(()));
                let _ = root.deliver_admitted(|| ControlFlow::Continue(()));
                Err(7_u8)
            });
            assert!(matches!(
                result,
                Err(Located {
                    cause: ProjectionError::RepeatedRoot,
                    ..
                })
            ));
        }
    }

    fn stateful_callback(effects: &Cell<usize>) -> impl FnMut() -> ControlFlow<()> + '_ {
        move || {
            effects.set(effects.get() + 1);
            ControlFlow::Continue(())
        }
    }

    /// Delivery a test producer calls with its callback.
    type Deliver<'call> = dyn FnMut(&mut dyn FnMut() -> ControlFlow<()>) -> ControlFlow<()> + 'call;

    fn stateful_producer<'state>(
        (producers, consumers): (&'state Cell<usize>, &'state Cell<usize>),
    ) -> impl FnOnce(&mut Deliver<'_>) -> Result<ControlFlow<()>, Infallible> + 'state {
        move |deliver| {
            producers.set(producers.get() + 1);
            let mut callback = stateful_callback(consumers);
            Ok(deliver(&mut callback))
        }
    }

    fn repeated_producer(
        effects: &Cell<usize>,
    ) -> impl FnOnce(&mut Deliver<'_>) -> Result<ControlFlow<()>, Infallible> + '_ {
        move |deliver| {
            let mut callback = stateful_callback(effects);
            let _ = deliver(&mut callback);
            Ok(deliver(&mut callback))
        }
    }

    fn callback_bytes<State, Callback>(_: impl FnOnce(State) -> Callback) -> usize {
        size_of::<Callback>()
            .saturating_add(size_of::<fn(State) -> Callback>())
            .saturating_add(size_of::<&mut dyn FnMut() -> ControlFlow<()>>())
            .saturating_add(size_of::<ControlFlow<()>>())
    }

    fn caller_bytes<State, Producer>(_: impl FnOnce(State) -> Producer) -> usize {
        size_of::<State>()
            .saturating_add(size_of::<fn(State) -> Producer>())
            .saturating_add(size_of::<Result<Result<Projection, Infallible>, Located>>())
    }

    #[test]
    fn transferred_setup_retires_before_producer_invocation() {
        use super::super::delivery::RootDelivery;
        use crate::{ReleaseToken, ScratchAccount};

        const SETUP_COUNT: u64 = 7;

        #[derive(Debug)]
        struct Account<'a>(&'a Cell<bool>);
        impl ScratchAccount for Account<'_> {
            fn reserve(
                &self,
                _: u64,
                _: u64,
            ) -> Result<crate::SourceScratchReceipt, ScratchRefusal> {
                Ok(crate::SourceScratchReceipt::raw())
            }
            fn release(&self, _: ReleaseToken, count: u64, _: u64) {
                if count == SETUP_COUNT {
                    self.0.set(true);
                }
            }
            fn admit_entries(&self, _: u64) -> Result<(), ScratchRefusal> {
                Ok(())
            }
        }
        fn callback(_: ()) -> impl FnMut() -> ControlFlow<()> {
            || ControlFlow::Continue(())
        }
        fn producer(
            released: &Cell<bool>,
        ) -> impl FnOnce(&mut RootDelivery<'_>) -> Result<ControlFlow<()>, Infallible> + '_
        {
            move |deliver| {
                assert!(released.get(), "setup remains live at producer invocation");
                Ok(deliver(&mut callback(())))
            }
        }

        let released = Cell::new(false);
        let account = Account(&released);
        let context = SourceContext::charged(&account);
        let setup = context.reserve(SETUP_COUNT, 1).unwrap();
        let outcome = try_root_protocol_from_state_with_transfer(
            &context,
            &released,
            producer,
            callback_bytes(callback),
            Some(setup),
        );
        assert!(matches!(outcome, Ok(Ok(Projection::Completed))));
        assert!(released.get());
    }

    #[test]
    fn transferred_setup_release_fault_stops_before_producer() {
        use crate::{ReleaseToken, ScratchAccount};

        const SETUP_COUNT: u64 = 7;

        #[derive(Debug)]
        struct Account<'a>(&'a Cell<bool>);
        impl ScratchAccount for Account<'_> {
            fn reserve(
                &self,
                _: u64,
                _: u64,
            ) -> Result<crate::SourceScratchReceipt, ScratchRefusal> {
                Ok(crate::SourceScratchReceipt::raw())
            }
            fn release(&self, _: ReleaseToken, count: u64, _: u64) {
                if count == SETUP_COUNT {
                    self.0.set(true);
                    crate::traversal::root_scope::record_fault(ProjectionError::ZeroRoot);
                }
            }
            fn admit_entries(&self, _: u64) -> Result<(), ScratchRefusal> {
                Ok(())
            }
        }

        let attempted = Cell::new(false);
        let account = Account(&attempted);
        let context = SourceContext::charged(&account);
        let _scope = RootScope::enter();
        let setup = context.reserve(SETUP_COUNT, 1).unwrap();
        let producers = Cell::new(0);
        let consumers = Cell::new(0);
        let outcome = try_root_protocol_from_state_with_transfer(
            &context,
            (&producers, &consumers),
            stateful_producer,
            callback_bytes(stateful_callback),
            Some(setup),
        );
        assert!(matches!(
            outcome,
            Err(Located {
                cause: ProjectionError::ZeroRoot,
                ..
            })
        ));
        assert!(attempted.get());
        assert_eq!(producers.get(), 0);
        assert_eq!(consumers.get(), 0);
    }

    #[test]
    fn stateful_root_refuses_before_effects_and_reuses_the_original_account() {
        let caller_bytes = caller_bytes(stateful_producer) as u64;
        for limit in [32 + caller_bytes, u64::MAX] {
            let account = LimitedScratchAccount::new(limit);
            let context = SourceContext::charged(&account);
            let sibling = context.reserve(1, 32).unwrap();
            let caller = context.reserve(1, caller_bytes).unwrap();
            let producers = Cell::new(0);
            let consumers = Cell::new(0);
            let outcome = try_root_protocol_from_state_in(
                &context,
                (&producers, &consumers),
                stateful_producer,
                callback_bytes(stateful_callback),
            );
            if limit == u64::MAX {
                assert!(matches!(outcome, Ok(Ok(Projection::Completed))));
                assert_eq!(producers.get(), 1);
                assert_eq!(consumers.get(), 1);
            } else {
                assert!(matches!(
                    outcome,
                    Err(Located {
                        cause: ProjectionError::Scratch(ScratchRefusal),
                        ..
                    })
                ));
                assert_eq!(producers.get(), 0);
                assert_eq!(consumers.get(), 0);
            }
            assert_eq!(account.retained(), 32 + caller_bytes);
            drop(caller);
            drop(sibling);
            assert_eq!(account.retained(), 0);
        }
    }

    #[test]
    fn stateful_root_refuses_each_handoff_and_slot_before_producer_effects() {
        use crate::{ReleaseToken, ScratchAccount};

        const ROOT_FRAME_ATTEMPTS: usize = 1;
        const SLOT_ROLES: usize = 4;
        const ATTEMPTS_PER_SLOT: usize = 3;

        #[derive(Debug)]
        struct RefusalAccount {
            armed: Cell<bool>,
            request: Cell<usize>,
            refused: usize,
            retained: Cell<u64>,
        }
        impl ScratchAccount for RefusalAccount {
            fn reserve(
                &self,
                count: u64,
                size: u64,
            ) -> Result<crate::SourceScratchReceipt, ScratchRefusal> {
                if self.armed.get() {
                    self.request.set(self.request.get() + 1);
                    if self.request.get() == self.refused {
                        return Err(ScratchRefusal);
                    }
                }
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
            }
            fn admit_entries(&self, _: u64) -> Result<(), ScratchRefusal> {
                Ok(())
            }
        }

        for refused in 1..=ROOT_FRAME_ATTEMPTS + SLOT_ROLES * ATTEMPTS_PER_SLOT {
            let account = RefusalAccount {
                armed: Cell::new(false),
                request: Cell::new(0),
                refused,
                retained: Cell::new(0),
            };
            let context = SourceContext::charged(&account);
            let sibling = context.reserve(1, 1).unwrap();
            let caller = context
                .reserve(1, caller_bytes(stateful_producer) as u64)
                .unwrap();
            let retained = account.retained.get();
            let producers = Cell::new(0);
            let consumers = Cell::new(0);
            account.armed.set(true);
            let outcome = try_root_protocol_from_state_in(
                &context,
                (&producers, &consumers),
                stateful_producer,
                callback_bytes(stateful_callback),
            );
            assert!(
                matches!(
                    outcome,
                    Err(Located {
                        cause: ProjectionError::Scratch(ScratchRefusal),
                        ..
                    })
                ),
                "request {refused}: {outcome:?}"
            );
            assert_eq!(account.request.get(), refused);
            assert_eq!(producers.get(), 0);
            assert_eq!(consumers.get(), 0);
            assert_eq!(account.retained.get(), retained);
            drop(caller);
            drop(sibling);
            assert_eq!(account.retained.get(), 0);
        }
    }

    #[test]
    fn stateful_root_rejects_a_second_delivery_before_its_callback() {
        let account = LimitedScratchAccount::new(u64::MAX);
        let context = SourceContext::charged(&account);
        let sibling = context.reserve(1, 32).unwrap();
        let caller_bytes = caller_bytes(repeated_producer) as u64;
        let caller = context.reserve(1, caller_bytes).unwrap();
        let effects = Cell::new(0);
        let outcome = try_root_protocol_from_state_in(
            &context,
            &effects,
            repeated_producer,
            callback_bytes(stateful_callback),
        );
        assert!(matches!(
            outcome,
            Err(Located {
                cause: ProjectionError::RepeatedRoot,
                ..
            })
        ));
        assert_eq!(effects.get(), 1);
        assert_eq!(account.retained(), 32 + caller_bytes);
        drop(caller);
        drop(sibling);
        assert_eq!(account.retained(), 0);
    }

    #[test]
    fn every_protocol_admission_refusal_releases_only_its_own_siblings() {
        for refused_request in 1..=5 {
            let account = LimitedScratchAccount::new(u64::MAX);
            let context = SourceContext::charged(&account);
            let sibling = context.reserve(1, 32).unwrap();
            let requests = Cell::new(0);
            let producer_effects = Cell::new(0);
            let consumer_effects = Cell::new(0);
            let outcome = run_root_protocol::<Infallible, _, Located>(
                |deliver| {
                    producer_effects.set(producer_effects.get() + 1);
                    Ok(deliver(&mut || {
                        consumer_effects.set(consumer_effects.get() + 1);
                        ControlFlow::Continue(())
                    }))
                },
                &|bytes| {
                    requests.set(requests.get() + 1);
                    if requests.get() == refused_request {
                        Err(ScratchRefusal)
                    } else {
                        context.reserve(1, bytes)
                    }
                },
                0,
            );
            assert!(
                matches!(
                    outcome,
                    Err(Located {
                        cause: ProjectionError::Scratch(ScratchRefusal),
                        ..
                    })
                ),
                "request {refused_request}: {outcome:?}"
            );
            assert_eq!(requests.get(), refused_request);
            assert_eq!(producer_effects.get(), usize::from(refused_request == 5));
            assert_eq!(consumer_effects.get(), 0);
            assert_eq!(account.retained(), 32);
            drop(sibling);
            assert_eq!(account.retained(), 0);
            assert!(crate::projection_checkpoint().unwrap().is_continue());
        }
    }

    #[test]
    fn outcome_admission_covers_each_reply_phase() {
        let account = LimitedScratchAccount::new(u64::MAX);
        let context = SourceContext::charged(&account);
        let requests = Cell::new(0);
        let observed_outcome_bytes = Cell::new(0);
        let called = Cell::new(false);
        let producer = |deliver: &mut Deliver<'_>| {
            called.set(true);
            Ok(deliver(&mut || ControlFlow::Continue(())))
        };
        let consumed = size_of_val(&producer);
        let outcome = run_root_protocol::<Infallible, _, Located>(
            producer,
            &|bytes| {
                requests.set(requests.get() + 1);
                if requests.get() == 3 {
                    observed_outcome_bytes.set(bytes);
                }
                context.reserve(1, bytes)
            },
            0,
        );
        let slot_bytes = size_of::<crate::ScratchGrant<'_>>();
        let completion_bytes = size_of::<Result<Result<Projection, Infallible>, Located>>();
        let producer_bytes = size_of::<Result<ControlFlow<()>, Infallible>>();
        let checking = producer_bytes + size_of::<Option<Located>>();
        let selecting = producer_bytes + completion_bytes;
        let projecting = size_of::<Result<Projection, ProjectionError>>() + completion_bytes;
        let returning = 2 * completion_bytes;
        let transfer = checking
            .max(selecting)
            .max(projecting)
            .max(returning)
            .max(size_of::<RootProtocolOutcomes<Infallible>>());
        assert_eq!(
            observed_outcome_bytes.get(),
            (slot_bytes + producer_bytes.max(transfer.saturating_sub(consumed))) as u64
        );
        assert!(called.get());
        assert_eq!(outcome, Ok(Ok(Projection::Completed)));
        assert_eq!(account.retained(), 0);
    }

    #[test]
    fn typed_stop_during_root_admission_precedes_later_effects() {
        for (stopped_request, refused) in
            (1..=5).flat_map(|request| [(request, false), (request, true)])
        {
            let account = LimitedScratchAccount::new(u64::MAX);
            let context = SourceContext::charged(&account);
            let sibling = context.reserve(1, 32).unwrap();
            let requests = Cell::new(0);
            let producers = Cell::new(0);
            let consumers = Cell::new(0);
            let outcome = crate::with_typed_failure_scope(|capture| {
                let projected = run_root_protocol::<Infallible, _, Located>(
                    |deliver| {
                        producers.set(producers.get() + 1);
                        Ok(deliver(&mut || {
                            consumers.set(consumers.get() + 1);
                            ControlFlow::Continue(())
                        }))
                    },
                    &|bytes| {
                        let grant = context.reserve(1, bytes)?;
                        requests.set(requests.get() + 1);
                        if requests.get() == stopped_request {
                            assert_eq!(capture.capture(), Ok(true));
                            if refused {
                                return Err(ScratchRefusal);
                            }
                        }
                        Ok(grant)
                    },
                    0,
                );
                assert!(matches!(projected, Ok(Ok(Projection::Stopped))));
                assert_eq!(requests.get(), stopped_request);
                assert_eq!(producers.get(), usize::from(stopped_request == 5));
                assert_eq!(consumers.get(), 0);
                assert_eq!(account.retained(), 32);
                Err::<(), _>(std::io::Error::from(std::io::ErrorKind::Interrupted))
            });
            assert!(
                matches!(outcome, Err(crate::TypedFailureBoundaryError::Operation(source)) if source.kind() == std::io::ErrorKind::Interrupted)
            );
            drop(sibling);
            assert_eq!(account.retained(), 0);
        }
    }

    #[test]
    fn admitted_protocol_preserves_stop_returned_cause_and_panic_cleanup() {
        let account = LimitedScratchAccount::new(u64::MAX);
        let context = SourceContext::charged(&account);
        for flow in [ControlFlow::Continue(()), ControlFlow::Break(())] {
            let outcome = try_root_protocol_located_in::<Infallible>(&context, |deliver| {
                Ok(deliver(&mut || flow))
            })
            .unwrap()
            .unwrap();
            assert_eq!(outcome, Projection::from(flow));
            assert_eq!(account.retained(), 0);
        }
        let outcome = try_root_protocol_located_in(&context, |_| Err(17));
        assert_eq!(outcome, Ok(Err(17)));
        assert_eq!(account.retained(), 0);
        let panic = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _ = try_root_protocol_located_in::<Infallible>(&context, |deliver| {
                Ok(deliver(&mut || panic!("deep protocol unwind")))
            });
        }));
        assert!(panic.is_err());
        assert_eq!(account.retained(), 0);
        assert!(crate::projection_checkpoint().unwrap().is_continue());
    }

    #[test]
    fn losing_borrowed_error_drops_inside_the_first_fault_scope() {
        struct ErrorOnDrop<'a>(&'a Cell<bool>);
        impl Drop for ErrorOnDrop<'_> {
            fn drop(&mut self) {
                assert!(matches!(
                    crate::projection_checkpoint(),
                    Err(ProjectionError::ZeroRoot)
                ));
                self.0.set(true);
            }
        }
        let account = LimitedScratchAccount::new(u64::MAX);
        let context = SourceContext::charged(&account);
        let dropped = Cell::new(false);
        let outcome = try_root_protocol_located_in(&context, |_| {
            assert!(matches!(
                root_protocol(|_| ControlFlow::Continue(())),
                Err(ProjectionError::ZeroRoot)
            ));
            Err(ErrorOnDrop(&dropped))
        });
        assert!(matches!(
            outcome,
            Err(Located {
                cause: ProjectionError::ZeroRoot,
                ..
            })
        ));
        assert!(dropped.get());
        assert_eq!(account.retained(), 0);
        assert!(crate::projection_checkpoint().unwrap().is_continue());
    }

    #[test]
    fn release_reentry_observes_the_root_scope_until_state_release() {
        struct Grant<'a>(&'a std::cell::RefCell<Vec<bool>>);
        impl Drop for Grant<'_> {
            fn drop(&mut self) {
                self.0.borrow_mut().push(matches!(
                    crate::projection_checkpoint(),
                    Err(ProjectionError::ZeroRoot)
                ));
            }
        }
        let observations = std::cell::RefCell::new(Vec::new());
        let outcome = run_root_protocol::<Infallible, _, Located>(
            |_| {
                assert!(matches!(
                    root_protocol(|_| ControlFlow::Continue(())),
                    Err(ProjectionError::ZeroRoot)
                ));
                Ok(ControlFlow::Continue(()))
            },
            &|_| Ok(Grant(&observations)),
            0,
        );
        assert!(matches!(
            outcome,
            Err(Located {
                cause: ProjectionError::ZeroRoot,
                ..
            })
        ));
        assert_eq!(*observations.borrow(), [true, true, true, false]);
        assert!(crate::projection_checkpoint().unwrap().is_continue());
    }

    #[test]
    fn transferred_root_state_keeps_resident_scope_through_slot_release() {
        use crate::traversal::protocol_slot_transfer::ProtocolSlotTransfer;
        use crate::{ReleaseToken, ScratchAccount, ScratchGrant};

        #[derive(Debug, Default)]
        struct ReleaseObserver {
            armed: Cell<bool>,
            observed: Cell<Option<bool>>,
            retained: Cell<u64>,
        }
        impl ScratchAccount for ReleaseObserver {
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
                    self.observed.set(Some(
                        crate::projection_checkpoint() == Err(ProjectionError::ZeroRoot),
                    ));
                }
            }
            fn admit_entries(&self, _: u64) -> Result<(), ScratchRefusal> {
                Ok(())
            }
        }

        let account = ReleaseObserver::default();
        let context = SourceContext::charged(&account);
        let bootstrap_bytes = size_of::<
            Result<ControlFlow<(), ProtocolSlotTransfer<'_, RootProtocolState>>, Located>,
        >() + size_of::<Result<ScratchGrant<'_>, ScratchRefusal>>()
            + size_of::<ScratchGrant<'_>>()
            + size_of::<Option<ScratchGrant<'_>>>()
            + size_of::<Option<ScratchGrant<'_>>>()
            + size_of::<Result<ControlFlow<()>, Located>>()
            + size_of::<Result<ControlFlow<()>, Located>>()
            + size_of::<fn(()) -> RootProtocolState>()
            + size_of::<Result<ControlFlow<()>, ProjectionError>>();
        let bootstrap = context.reserve(1, bootstrap_bytes as u64).unwrap();
        let ControlFlow::Continue(mut transfer) =
            ProtocolSlot::new_checked_in_from_state_transfer(&context, 0, (), root_state).unwrap()
        else {
            panic!("unexpected root-state stop");
        };
        assert!(transfer.finish_construction().unwrap().is_continue());
        crate::traversal::root_scope::record_fault(ProjectionError::ZeroRoot);
        drop(transfer.scope);
        account.armed.set(true);
        drop(transfer.resident);
        assert_eq!(account.observed.get(), Some(true));
        assert_eq!(
            crate::projection_checkpoint(),
            Ok(ControlFlow::Continue(()))
        );
        drop(bootstrap);
        assert_eq!(
            crate::projection_checkpoint(),
            Ok(ControlFlow::Continue(()))
        );
        assert_eq!(account.retained.get(), 0);
    }
}
