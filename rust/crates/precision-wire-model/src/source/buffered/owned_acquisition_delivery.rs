use std::{cell::Cell, ops::ControlFlow};

use super::BufferedSource;
use super::acquisition_failure::AcquisitionFailure;
use crate::source::container_projection::{
    scoped_consumption_root_frame_bytes, with_scoped_consumption_source_root,
};
use crate::traversal::root_protocol::{RootDelivery, try_root_protocol_from_state_with_transfer};
use crate::traversal::root_scope::Located;
use crate::{
    BufferedConsumption, BufferedSourceError, Projection, ProjectionError, SourceContext,
    SourceNode, SourceValue, SourceVisitor,
};

enum DeliveryConsumer<'call> {
    Root(&'call mut SourceVisitor<'call>),
    Acquired(&'call mut dyn for<'scope> FnMut(BufferedSource<'scope>) -> ControlFlow<()>),
}

struct DeliveryProducer<'call, 'visitor, 'account, S: SourceValue + ?Sized> {
    context: &'call SourceContext<'account>,
    source: &'call S,
    consumption: Option<BufferedConsumption>,
    visitor: DeliveryConsumer<'visitor>,
    capture: &'call crate::TypedFailureCapture,
    selected: &'call Cell<Option<BufferedSourceError>>,
}

struct DeliveryRoot<'call, 'visitor, 'delivery, 'account> {
    context: &'call SourceContext<'account>,
    visitor: &'call mut DeliveryConsumer<'visitor>,
    consumption: BufferedConsumption,
    delivery: &'call mut RootDelivery<'delivery>,
    failure: &'call mut Option<BufferedSourceError>,
    capture: &'call crate::TypedFailureCapture,
    selected: &'call Cell<Option<BufferedSourceError>>,
}

struct NormalizedRoot<'call, 'visitor, 'delivery> {
    visitor: &'call mut DeliveryConsumer<'visitor>,
    consumption: BufferedConsumption,
    delivery: &'call mut RootDelivery<'delivery>,
}

struct DeliveryThunk<'call, 'visitor, 'node> {
    visitor: &'call mut DeliveryConsumer<'visitor>,
    consumption: BufferedConsumption,
    node: SourceNode<'node>,
}

fn delivery_thunk<'call, 'visitor: 'call, 'node: 'call>(
    state: DeliveryThunk<'call, 'visitor, 'node>,
) -> impl FnMut() -> ControlFlow<()> + 'call {
    move || match &mut *state.visitor {
        DeliveryConsumer::Root(visitor) => visitor(state.node),
        DeliveryConsumer::Acquired(visitor) => visitor(BufferedSource::with_consumption(
            state.node,
            state.consumption,
        )),
    }
}

fn normalized_root<'call, 'visitor: 'call, 'delivery: 'call>(
    state: NormalizedRoot<'call, 'visitor, 'delivery>,
) -> impl FnMut(SourceNode<'_>) -> ControlFlow<()> + 'call {
    move |node| {
        let mut consume = delivery_thunk(DeliveryThunk {
            visitor: &mut *state.visitor,
            consumption: state.consumption,
            node,
        });
        (state.delivery)(&mut consume)
    }
}

fn delivery_root<'call, 'visitor: 'call, 'delivery: 'call, 'account: 'call>(
    state: DeliveryRoot<'call, 'visitor, 'delivery, 'account>,
) -> impl FnMut(SourceNode<'_>) -> ControlFlow<()> + 'call {
    move |node| {
        let mut normalized = normalized_root(NormalizedRoot {
            visitor: &mut *state.visitor,
            consumption: state.consumption,
            delivery: &mut *state.delivery,
        });
        match with_scoped_consumption_source_root(
            state.context,
            node,
            state.consumption,
            true,
            &mut normalized,
        ) {
            Ok(flow) => flow,
            Err(source) => {
                *state.failure = Some(source);
                super::acquisition_result::select_failure(state.capture, state.selected, source)
            }
        }
    }
}

fn delivery_bytes<
    'call,
    'visitor: 'call,
    'delivery: 'call,
    'account: 'call,
    'node: 'call,
    Root,
    Normalized,
    Thunk,
    RootConstructor,
    NormalizedConstructor,
    ThunkConstructor,
>(
    _: RootConstructor,
    _: NormalizedConstructor,
    _: ThunkConstructor,
) -> Result<usize, ProjectionError>
where
    RootConstructor: FnOnce(DeliveryRoot<'call, 'visitor, 'delivery, 'account>) -> Root,
    NormalizedConstructor: FnOnce(NormalizedRoot<'call, 'visitor, 'delivery>) -> Normalized,
    ThunkConstructor: FnOnce(DeliveryThunk<'call, 'visitor, 'node>) -> Thunk,
{
    let root = u64::try_from(scoped_consumption_root_frame_bytes()?)
        .map_err(|_| ProjectionError::WorkspaceSizeOverflow)?;
    // Each state moves into its callback. The callbacks themselves stay
    // live together while the provider delivers its normalized root.
    let bytes = crate::checked_workspace_size(
        root,
        &[
            size_of::<RootConstructor>(),
            size_of::<NormalizedConstructor>(),
            size_of::<ThunkConstructor>(),
            size_of::<DeliveryRoot<'call, 'visitor, 'delivery, 'account>>().max(size_of::<Root>()),
            size_of::<NormalizedRoot<'call, 'visitor, 'delivery>>().max(size_of::<Normalized>()),
            size_of::<DeliveryThunk<'call, 'visitor, 'node>>().max(size_of::<Thunk>()),
            size_of::<SourceNode<'node>>(),
            size_of::<Result<ControlFlow<()>, BufferedSourceError>>(),
            size_of::<ControlFlow<()>>(),
        ],
    )?;
    usize::try_from(bytes).map_err(|_| ProjectionError::WorkspaceSizeOverflow)
}

fn delivery_producer<'call, 'visitor: 'call, 'account: 'call, S: SourceValue + ?Sized + 'call>(
    mut state: DeliveryProducer<'call, 'visitor, 'account, S>,
) -> impl FnOnce(&mut RootDelivery<'_>) -> Result<ControlFlow<()>, BufferedSourceError> + 'call {
    move |delivery| {
        let consumption = state
            .consumption
            .unwrap_or_else(|| state.source.buffered_consumption());
        let ControlFlow::Continue(mut failure) = AcquisitionFailure::new(Some(state.context))?
        else {
            return Ok(ControlFlow::Break(()));
        };
        let mut callback = delivery_root(DeliveryRoot {
            context: state.context,
            visitor: &mut state.visitor,
            consumption,
            delivery,
            failure: &mut failure.cause,
            capture: state.capture,
            selected: state.selected,
        });
        let produced = state.source.visit_buffered_source_root(&mut callback);
        drop(callback);
        match (failure.cause, produced) {
            (Some(_), _) => Ok(ControlFlow::Break(())),
            (None, Err(source)) => Ok(super::acquisition_result::select_failure(
                state.capture,
                state.selected,
                source,
            )),
            (None, Ok(flow)) => Ok(flow),
        }
    }
}

fn caller_frames<
    'call,
    'visitor: 'call,
    'account: 'call,
    S: SourceValue + ?Sized + 'call,
    Producer,
    Constructor,
>(
    _: Constructor,
) -> Result<(u64, u64), ProjectionError>
where
    Constructor: FnOnce(DeliveryProducer<'call, 'visitor, 'account, S>) -> Producer,
{
    let preparation = crate::checked_workspace_size(
        0,
        &[
            size_of::<Constructor>(),
            size_of::<DeliveryProducer<'call, 'visitor, 'account, S>>(),
            size_of::<DeliveryProducer<'call, 'visitor, 'account, S>>(),
            size_of::<fn(DeliveryProducer<'call, 'visitor, 'account, S>) -> Producer>(),
            size_of::<DeliveryInvocation<'call, 'account, S>>(),
            size_of::<DeliveryInvocation<'call, 'account, S>>(),
            size_of::<
                fn(
                    &crate::TypedFailureCapture,
                    DeliveryInvocation<'call, 'account, S>,
                ) -> Result<Projection, BufferedSourceError>,
            >(),
            size_of::<Result<crate::ScratchGrant<'account>, crate::ScratchRefusal>>(),
            size_of::<crate::ScratchGrant<'account>>(),
        ],
    )?;
    let retained = crate::checked_workspace_size(
        0,
        &[
            size_of::<crate::TypedFailureCapture>(),
            size_of::<Cell<Option<BufferedSourceError>>>(),
            super::acquisition_result::selection_bytes()?,
            size_of::<Result<Projection, crate::TypedFailureBoundaryError<BufferedSourceError>>>(),
            size_of::<Result<ControlFlow<(), AcquisitionFailure<'account>>, ProjectionError>>(),
            size_of::<Result<Result<Projection, BufferedSourceError>, Located>>(),
            size_of::<Result<Result<Projection, BufferedSourceError>, Located>>(),
            size_of::<Result<Projection, BufferedSourceError>>(),
            size_of::<Result<Projection, BufferedSourceError>>(),
            size_of::<Result<usize, ProjectionError>>(),
            size_of::<usize>(),
            size_of::<crate::ScratchGrant<'account>>(),
            size_of::<crate::traversal::root_scope::RootScope>(),
            size_of::<BufferedConsumption>(),
        ],
    )?;
    Ok((retained, preparation))
}

pub(super) fn deliver_owned_source(
    context: &SourceContext<'_>,
    source: &dyn SourceValue,
    visitor: &mut SourceVisitor<'_>,
) -> Result<Projection, BufferedSourceError> {
    deliver_source(
        context,
        source,
        Some(BufferedConsumption::Owned),
        DeliveryConsumer::Root(visitor),
    )
}

pub(super) fn deliver_acquired_source<S: SourceValue + ?Sized>(
    context: &SourceContext<'_>,
    source: &S,
    consumption: Option<BufferedConsumption>,
    visitor: &mut dyn for<'scope> FnMut(BufferedSource<'scope>) -> ControlFlow<()>,
) -> Result<Projection, BufferedSourceError> {
    deliver_source(
        context,
        source,
        consumption,
        DeliveryConsumer::Acquired(visitor),
    )
}

fn deliver_source<'call, 'account: 'call, S: SourceValue + ?Sized>(
    context: &'call SourceContext<'account>,
    source: &'call S,
    consumption: Option<BufferedConsumption>,
    visitor: DeliveryConsumer<'call>,
) -> Result<Projection, BufferedSourceError> {
    if crate::projection_checkpoint()?.is_break() {
        return Ok(Projection::Stopped);
    }
    let _scope = crate::traversal::root_scope::RootScope::enter();
    let (retained, preparation) = caller_frames(delivery_producer::<S>)
        .map_err(crate::traversal::root_scope::record_fault)?;
    let frame = context.reserve(1, retained);
    if crate::projection_checkpoint()?.is_break() {
        return Ok(Projection::Stopped);
    }
    let frame = frame.map_err(ProjectionError::from)?;
    let setup = context.reserve(1, preparation);
    if crate::projection_checkpoint()?.is_break() {
        return Ok(Projection::Stopped);
    }
    let setup = setup.map_err(ProjectionError::from)?;
    let invocation = DeliveryInvocation {
        context,
        source,
        consumption,
        visitor,
        frame,
        setup,
    };
    crate::with_typed_failure_state(invocation, delivery_scoped::<S>).map_err(|error| match error {
        crate::TypedFailureBoundaryError::Operation(source) => source,
        crate::TypedFailureBoundaryError::Unreported => BufferedSourceError::UnreportedTypedFailure,
    })
}

struct DeliveryInvocation<'call, 'account, S: SourceValue + ?Sized> {
    context: &'call SourceContext<'account>,
    source: &'call S,
    consumption: Option<BufferedConsumption>,
    visitor: DeliveryConsumer<'call>,
    frame: crate::ScratchGrant<'account>,
    setup: crate::ScratchGrant<'account>,
}

fn delivery_scoped<S: SourceValue + ?Sized>(
    capture: &crate::TypedFailureCapture,
    invocation: DeliveryInvocation<'_, '_, S>,
) -> Result<Projection, BufferedSourceError> {
    let selected = Cell::new(None);
    let result = match delivery_bytes(delivery_root, normalized_root, delivery_thunk) {
        Ok(bytes) => try_root_protocol_from_state_with_transfer(
            invocation.context,
            DeliveryProducer {
                context: invocation.context,
                source: invocation.source,
                consumption: invocation.consumption,
                visitor: invocation.visitor,
                capture,
                selected: &selected,
            },
            delivery_producer::<S>,
            bytes,
            Some(invocation.setup),
        ),
        Err(source) => Err(crate::traversal::root_scope::record_located(source)),
    };
    super::acquisition_result::finish_acquisition(result, invocation.frame, capture, &selected)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::source::test_support::LimitedScratchAccount;

    #[derive(Debug, Default)]
    struct Source {
        metadata_calls: Cell<usize>,
        acquisition_calls: Cell<usize>,
        metadata_fault: Option<ProjectionError>,
    }

    impl SourceValue for Source {
        fn buffered_consumption(&self) -> BufferedConsumption {
            self.metadata_calls.set(self.metadata_calls.get() + 1);
            if let Some(source) = self.metadata_fault {
                crate::traversal::root_scope::record_fault(source);
            }
            BufferedConsumption::Owned
        }

        fn visit_source_root(&self, visitor: &mut SourceVisitor<'_>) -> ControlFlow<()> {
            visitor(SourceNode::Null)
        }

        fn visit_buffered_source_root(
            &self,
            visitor: &mut SourceVisitor<'_>,
        ) -> Result<ControlFlow<()>, BufferedSourceError> {
            self.acquisition_calls.set(self.acquisition_calls.get() + 1);
            Ok(visitor(SourceNode::Null))
        }
    }

    #[test]
    fn caller_frame_refusal_precedes_provider_and_raised_bound_completes() {
        let (retained, preparation) = caller_frames(delivery_producer::<Source>).unwrap();
        for limit in [32 + retained - 1, 32 + retained + preparation - 1, u64::MAX] {
            let account = LimitedScratchAccount::new(limit);
            let context = SourceContext::charged(&account);
            let sibling = context.reserve(1, 32).unwrap();
            let source = Source::default();
            let mut delivered = 0;
            let outcome = deliver_acquired_source(&context, &source, None, &mut |acquired| {
                assert!(matches!(acquired.node(), SourceNode::Null));
                delivered += 1;
                ControlFlow::Continue(())
            });
            if limit == u64::MAX {
                assert_eq!(outcome, Ok(Projection::Completed));
                assert_eq!(source.metadata_calls.get(), 1);
                assert_eq!(source.acquisition_calls.get(), 1);
                assert_eq!(delivered, 1);
            } else {
                assert_eq!(
                    outcome,
                    Err(BufferedSourceError::Scratch(crate::ScratchRefusal))
                );
                assert_eq!(source.metadata_calls.get(), 0);
                assert_eq!(source.acquisition_calls.get(), 0);
                assert_eq!(delivered, 0);
            }
            assert_eq!(account.retained(), 32);
            drop(sibling);
            assert_eq!(account.retained(), 0);
        }
    }

    #[test]
    fn preparation_release_fault_precedes_the_acquisition_provider() {
        use crate::{ReleaseToken, ScratchAccount, ScratchRefusal, SourceScratchReceipt};

        #[derive(Debug)]
        struct ReleaseFault {
            memory: LimitedScratchAccount,
            preparation: Cell<Option<u64>>,
        }

        impl ScratchAccount for ReleaseFault {
            fn reserve(
                &self,
                count: u64,
                size: u64,
            ) -> Result<SourceScratchReceipt, ScratchRefusal> {
                self.memory.reserve(count, size)
            }

            fn release(&self, token: ReleaseToken, count: u64, size: u64) {
                self.memory.release(token, count, size);
                if self.preparation.get() == Some(size) && count == 1 {
                    self.preparation.set(None);
                    crate::traversal::root_scope::record_fault(ProjectionError::ZeroRoot);
                }
            }

            fn admit_entries(&self, count: u64) -> Result<(), ScratchRefusal> {
                self.memory.admit_entries(count)
            }
        }

        let (_, preparation) = caller_frames(delivery_producer::<Source>).unwrap();
        let account = ReleaseFault {
            memory: LimitedScratchAccount::new(u64::MAX),
            preparation: Cell::new(Some(preparation)),
        };
        let context = SourceContext::charged(&account);
        let sibling = context.reserve(1, 32).unwrap();
        let source = Source::default();
        let outer = crate::traversal::root_scope::RootScope::enter();
        let result = crate::with_source_occurrence(11, || {
            deliver_acquired_source(&context, &source, None, &mut |_| panic!("release fault"))
        });
        assert_eq!(
            result,
            Err(BufferedSourceError::Protocol(ProjectionError::ZeroRoot))
        );
        assert_eq!(
            crate::traversal::root_scope::pending_located()
                .unwrap()
                .occurrence,
            Some(11),
        );
        assert_eq!(account.preparation.get(), None);
        assert_eq!(source.metadata_calls.get(), 0);
        assert_eq!(source.acquisition_calls.get(), 0);
        assert_eq!(account.memory.retained(), 32);
        drop(outer);
        drop(sibling);
        assert_eq!(account.memory.retained(), 0);
    }

    #[test]
    fn metadata_fault_precedes_raw_acquisition_and_unwinds_to_the_original_sibling() {
        let account = LimitedScratchAccount::new(u64::MAX);
        let context = SourceContext::charged(&account);
        let sibling = context.reserve(1, 32).unwrap();
        let source = Source {
            metadata_fault: Some(ProjectionError::ZeroRoot),
            ..Source::default()
        };
        assert_eq!(
            deliver_acquired_source(&context, &source, None, &mut |_| panic!("metadata fault")),
            Err(BufferedSourceError::Protocol(ProjectionError::ZeroRoot))
        );
        assert_eq!(source.metadata_calls.get(), 1);
        assert_eq!(source.acquisition_calls.get(), 0);
        assert_eq!(account.retained(), 32);
        assert_eq!(
            deliver_acquired_source(
                &context,
                &source,
                Some(BufferedConsumption::Owned),
                &mut |_| ControlFlow::Continue(()),
            ),
            Ok(Projection::Completed)
        );
        assert_eq!(source.metadata_calls.get(), 1);
        assert_eq!(source.acquisition_calls.get(), 1);
        assert_eq!(account.retained(), 32);
        drop(sibling);
        assert_eq!(account.retained(), 0);
    }
}
