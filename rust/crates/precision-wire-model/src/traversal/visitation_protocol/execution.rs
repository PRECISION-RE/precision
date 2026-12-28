use std::error::Error;
use std::ops::ControlFlow;

use super::outcomes::VisitationOutcomes;
use super::state::VisitationState;
use crate::traversal::protocol_slot::ProtocolSlot;
use crate::traversal::root_scope::Located;
use crate::{
    Projection, ProjectionVisitError, ScratchRefusal, SourceContext, projection_checkpoint,
};

pub(crate) fn visitation_protocol<Domain: Error + 'static>(
    produce: impl FnOnce(
        &mut dyn FnMut(&mut dyn FnMut() -> Result<ControlFlow<()>, Domain>) -> ControlFlow<()>,
    ) -> ControlFlow<()>,
) -> Result<Projection, ProjectionVisitError<Domain>> {
    if visitation_checkpoint()? {
        return Ok(Projection::Stopped);
    }
    let capture = crate::TypedFailureCapture::new();
    let state = VisitationState::with_capture(&capture);
    let admit = |_| Ok(());
    let produced = produce(&mut state.delivery(&admit));
    state.finish(produced)
}

pub(crate) fn visitation_protocol_with_context<Domain: Error + 'static>(
    context: Option<&SourceContext<'_>>,
    produce: impl FnOnce(
        &mut dyn FnMut(&mut dyn FnMut() -> Result<ControlFlow<()>, Domain>) -> ControlFlow<()>,
    ) -> ControlFlow<()>,
) -> Result<Projection, ProjectionVisitError<Domain>> {
    match context {
        Some(context) => {
            if visitation_checkpoint()? {
                return Ok(Projection::Stopped);
            }
            run_admitted(produce, &|bytes| context.reserve(1, bytes))
        }
        None => visitation_protocol(produce),
    }
}

/// Runs the concrete producer while the caller retains its arguments and reply.
pub(crate) fn visitation_protocol_from_state_with_context<'account, Domain, State>(
    context: &SourceContext<'account>,
    capture: &crate::TypedFailureCapture,
    producer_additional_bytes: usize,
    state: State,
    visit: fn(
        State,
        &super::delivery::VisitationDelivery<'_, 'account, Domain>,
        crate::ScopedSourceScratchReceipt<'account>,
    ) -> ControlFlow<()>,
) -> Result<Projection, ProjectionVisitError<Domain>>
where
    Domain: Error + 'static,
{
    use crate::traversal::protocol_slot::reserve_checked_scoped_workspace;
    use crate::traversal::root_scope::{RootScope, record_fault};

    if visitation_checkpoint()? {
        return Ok(Projection::Stopped);
    }
    let _scope = RootScope::enter();
    let projection = |source| ProjectionVisitError::Projection { source };
    let reserve = |bytes| {
        reserve_checked_scoped_workspace(context, bytes)
            .map_err(|located| projection(located.cause))
    };
    let outcome = {
        // The entry owns the admission result while it is moved into a
        // resident grant. Keep the original setup release before visiting.
        let ControlFlow::Continue(setup) =
            reserve(size_of::<crate::ScopedSourceScratchReceipt<'account>>() as u64)?
        else {
            return Ok(Projection::Stopped);
        };
        let resident = crate::checked_workspace_size(
            0,
            &[
                size_of::<VisitationState<'_, Domain>>(),
                size_of::<super::delivery::VisitationDelivery<'_, 'account, Domain>>(),
                size_of::<crate::ScopedSourceScratchReceipt<'account>>(),
                size_of::<crate::ScopedSourceScratchReceipt<'account>>(),
                size_of::<ControlFlow<()>>(),
            ],
        )
        .map_err(|source| projection(record_fault(source)))?;
        let ControlFlow::Continue(_resident) = reserve(resident)? else {
            return Ok(Projection::Stopped);
        };
        let bootstrap_bytes = crate::checked_workspace_size(0, &[producer_additional_bytes])
            .map_err(|source| projection(record_fault(source)))?;
        let ControlFlow::Continue(bootstrap) = reserve(bootstrap_bytes)? else {
            return Ok(Projection::Stopped);
        };
        let visitation = VisitationState::with_capture(capture);
        let delivery = super::delivery::VisitationDelivery {
            state: &visitation,
            context,
        };
        drop(setup);
        if visitation_checkpoint()? {
            return Ok(Projection::Stopped);
        }
        visitation.finish(visit(state, &delivery, bootstrap))
    };
    // The original outcome remains live during this checkpoint. Only the
    // chosen protocol cause is promoted to the domain-sized result.
    let stopped = projection_checkpoint();
    match outcome {
        Err(source) => Err(source),
        Ok(projected) => match stopped.map_err(projection)? {
            ControlFlow::Continue(()) => Ok(projected),
            ControlFlow::Break(()) => Ok(Projection::Stopped),
        },
    }
}

pub(crate) fn visitation_entry_bytes<Domain: Error + 'static>() -> usize {
    type Grant<'account> = crate::ScopedSourceScratchReceipt<'account>;
    type Receive<'account> = Result<ControlFlow<(), Grant<'account>>, Located>;
    let raw = size_of::<Result<Grant<'_>, ScratchRefusal>>();
    let checked =
        size_of::<Result<Grant<'_>, Located>>() + size_of::<Result<ControlFlow<()>, Located>>();
    let receiving = raw.max(checked).max(size_of::<Receive<'_>>());
    let returning = size_of::<Result<Projection, ProjectionVisitError<Domain>>>()
        + size_of::<Result<ControlFlow<()>, crate::ProjectionError>>();
    size_of::<(&SourceContext<'_>, &crate::TypedFailureCapture, usize)>()
        .saturating_add(size_of::<fn()>())
        .saturating_add(size_of::<&SourceContext<'_>>())
        .saturating_add(receiving.max(returning))
}

fn visitation_checkpoint<Domain: Error + 'static>() -> Result<bool, ProjectionVisitError<Domain>> {
    projection_checkpoint()
        .map(|flow| flow.is_break())
        .map_err(|source| ProjectionVisitError::Projection { source })
}

fn run_admitted<Domain: Error + 'static, Grant>(
    produce: impl FnOnce(
        &mut dyn FnMut(&mut dyn FnMut() -> Result<ControlFlow<()>, Domain>) -> ControlFlow<()>,
    ) -> ControlFlow<()>,
    admit: &impl Fn(u64) -> Result<Grant, ScratchRefusal>,
) -> Result<Projection, ProjectionVisitError<Domain>> {
    let _scope = crate::traversal::root_scope::RootScope::enter();
    let capture_bytes = size_of::<(Grant, crate::TypedFailureCapture)>()
        .saturating_add(size_of::<Result<Grant, ScratchRefusal>>())
        .saturating_add(size_of::<Result<Grant, ProjectionVisitError<Domain>>>())
        .saturating_add(size_of::<Result<Projection, ProjectionVisitError<Domain>>>())
        .saturating_add(size_of::<Result<Projection, ProjectionVisitError<Domain>>>());
    let admission = admit(u64::try_from(capture_bytes).unwrap_or(u64::MAX)).map_err(|source| {
        ProjectionVisitError::Projection {
            source: crate::traversal::root_scope::record_fault(source.into()),
        }
    });
    if visitation_checkpoint()? {
        return Ok(Projection::Stopped);
    }
    let capture_owner = (admission?, crate::TypedFailureCapture::new());
    let outcome = 'execution: {
        let state = match admit_slot(admit, || {
            VisitationState::<Domain>::with_capture(&capture_owner.1)
        }) {
            Ok(state) => state,
            Err(source) => break 'execution Err(source),
        };
        let ControlFlow::Continue(state) = state else {
            break 'execution Ok(Projection::Stopped);
        };
        let producer = match admit_slot(admit, || produce) {
            Ok(producer) => producer,
            Err(source) => break 'execution Err(source),
        };
        let ControlFlow::Continue(producer) = producer else {
            break 'execution Ok(Projection::Stopped);
        };
        let outcomes = match admit_slot(admit, VisitationOutcomes::<Domain>::new) {
            Ok(outcomes) => outcomes,
            Err(source) => break 'execution Err(source),
        };
        let ControlFlow::Continue(mut outcomes) = outcomes else {
            break 'execution Ok(Projection::Stopped);
        };
        let delivery = match admit_slot(admit, || state.value.delivery(admit)) {
            Ok(delivery) => delivery,
            Err(source) => break 'execution Err(source),
        };
        let ControlFlow::Continue(mut delivery) = delivery else {
            break 'execution Ok(Projection::Stopped);
        };
        outcomes.value.produced = Some((producer.value)(&mut delivery.value));
        outcomes.value.finish(&state.value)
    };
    drop(capture_owner.0);
    let stopped = visitation_checkpoint();
    drop(capture_owner.1);
    match outcome {
        Err(source) => Err(source),
        Ok(Projection::Stopped) => {
            stopped?;
            Ok(Projection::Stopped)
        }
        Ok(completed) => {
            if stopped? {
                Ok(Projection::Stopped)
            } else {
                Ok(completed)
            }
        }
    }
}

fn admit_slot<Domain: Error + 'static, Value, Grant>(
    admit: &impl Fn(u64) -> Result<Grant, ScratchRefusal>,
    make: impl FnOnce() -> Value,
) -> Result<ControlFlow<(), ProtocolSlot<Value, Grant>>, ProjectionVisitError<Domain>> {
    ProtocolSlot::new_checked(admit, make).map_err(|located: Located| {
        ProjectionVisitError::Projection {
            source: located.cause,
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::source::test_support::LimitedScratchAccount;
    use crate::{ProjectionError, projection_checkpoint};
    use std::cell::Cell;

    #[test]
    fn setup_release_stops_before_visiting_positions() {
        use crate::{ReleaseToken, ScratchAccount, SourceScratchReceipt, TypedFailureCapture};
        use std::{convert::Infallible, io};

        #[derive(Debug)]
        struct StopOnRelease<'capture>(&'capture TypedFailureCapture);

        impl ScratchAccount for StopOnRelease<'_> {
            fn reserve(&self, _: u64, _: u64) -> Result<SourceScratchReceipt, ScratchRefusal> {
                Ok(SourceScratchReceipt::raw())
            }

            fn release(&self, _: ReleaseToken, _: u64, _: u64) {
                let _ = self.0.capture();
            }

            fn admit_entries(&self, _: u64) -> Result<(), ScratchRefusal> {
                Ok(())
            }
        }

        let outcome = crate::with_typed_failure_scope(|capture| {
            let account = StopOnRelease(capture);
            let context = SourceContext::charged(&account);
            let _entry = context
                .reserve(1, visitation_entry_bytes::<Infallible>() as u64)
                .unwrap();
            let visited = visitation_protocol_from_state_with_context::<Infallible, _>(
                &context,
                capture,
                0,
                (),
                |(), _, _| panic!("setup release must stop delivery"),
            );
            assert!(matches!(visited, Ok(Projection::Stopped)));
            Err::<(), _>(io::Error::from(io::ErrorKind::Interrupted))
        });
        assert!(
            matches!(outcome, Err(crate::TypedFailureBoundaryError::Operation(source))
            if source.kind() == io::ErrorKind::Interrupted)
        );
    }

    #[test]
    fn admitted_visitation_keeps_the_selected_error_through_state_grant_release() {
        struct StateGrant<'a> {
            state_role: bool,
            attempted: &'a Cell<bool>,
            saw_stop: &'a Cell<bool>,
        }
        impl Drop for StateGrant<'_> {
            fn drop(&mut self) {
                if self.state_role {
                    self.saw_stop
                        .set(crate::traversal::typed_failure_scope::pending_typed_failure());
                    self.attempted.set(true);
                    crate::traversal::root_scope::record_fault(ProjectionError::ZeroRoot);
                }
            }
        }

        let admission_count = Cell::new(0);
        let attempted = Cell::new(false);
        let saw_stop = Cell::new(false);
        let root_scope = crate::traversal::root_scope::RootScope::enter();
        let admit = |_: u64| {
            let index = admission_count.get();
            admission_count.set(index + 1);
            Ok::<_, ScratchRefusal>(StateGrant {
                state_role: index == 1,
                attempted: &attempted,
                saw_stop: &saw_stop,
            })
        };
        let result = run_admitted(
            |deliver| {
                deliver(&mut || {
                    Err::<ControlFlow<()>, _>(std::io::Error::from(std::io::ErrorKind::Interrupted))
                })
            },
            &admit,
        );
        assert!(attempted.get());
        assert!(saw_stop.get());
        assert!(crate::traversal::root_scope::pending_fault().is_none());
        assert!(
            matches!(result, Err(ProjectionVisitError::Visitor { source }) if source.kind() == std::io::ErrorKind::Interrupted)
        );
        drop(root_scope);
        assert_eq!(projection_checkpoint(), Ok(ControlFlow::Continue(())));
    }

    #[test]
    fn admitted_visitation_checks_the_capture_grant_release_before_success() {
        struct CaptureGrant<'a> {
            capture_role: bool,
            capture: &'a crate::TypedFailureCapture,
            attempted: &'a Cell<bool>,
        }
        impl Drop for CaptureGrant<'_> {
            fn drop(&mut self) {
                if self.capture_role {
                    self.attempted.set(true);
                    assert_eq!(self.capture.capture(), Ok(true));
                }
            }
        }

        let boundary = crate::with_typed_failure_scope(|capture| {
            let admission_count = Cell::new(0);
            let attempted = Cell::new(false);
            let admit = |_: u64| {
                let index = admission_count.get();
                admission_count.set(index + 1);
                Ok::<_, ScratchRefusal>(CaptureGrant {
                    capture_role: index == 0,
                    capture,
                    attempted: &attempted,
                })
            };
            let result = run_admitted::<std::io::Error, _>(
                |deliver| deliver(&mut || Ok(ControlFlow::Continue(()))),
                &admit,
            );
            assert!(matches!(result, Ok(Projection::Stopped)));
            assert!(attempted.get());
            Err::<(), _>(std::io::Error::from(std::io::ErrorKind::Interrupted))
        });
        assert!(
            matches!(boundary, Err(crate::TypedFailureBoundaryError::Operation(source)) if source.kind() == std::io::ErrorKind::Interrupted)
        );
    }
    use std::convert::Infallible;

    #[test]
    fn every_visitation_admission_precedes_its_effect_and_preserves_siblings() {
        for refused_request in 1..=6 {
            let account = LimitedScratchAccount::new(u64::MAX);
            let context = SourceContext::charged(&account);
            let sibling = context.reserve(1, 32).unwrap();
            let requests = Cell::new(0);
            let producers = Cell::new(0);
            let consumers = Cell::new(0);
            let outcome = run_admitted::<Infallible, _>(
                |deliver| {
                    producers.set(producers.get() + 1);
                    deliver(&mut || {
                        consumers.set(consumers.get() + 1);
                        Ok(ControlFlow::Continue(()))
                    })
                },
                &|bytes| {
                    requests.set(requests.get() + 1);
                    if requests.get() == refused_request {
                        Err(ScratchRefusal)
                    } else {
                        context.reserve(1, bytes)
                    }
                },
            );
            assert!(
                matches!(
                    outcome,
                    Err(ProjectionVisitError::Projection {
                        source: ProjectionError::Scratch(ScratchRefusal)
                    })
                ),
                "{outcome:?}"
            );
            assert_eq!(requests.get(), refused_request);
            assert_eq!(producers.get(), usize::from(refused_request == 6));
            assert_eq!(consumers.get(), 0);
            assert_eq!(account.retained(), 32);
            drop(sibling);
            assert_eq!(account.retained(), 0);
            assert!(projection_checkpoint().unwrap().is_continue());
        }
    }

    #[test]
    fn typed_stop_during_admission_precedes_later_admission_and_production() {
        for (stopped_request, refused) in
            (1..=6).flat_map(|request| [(request, false), (request, true)])
        {
            let account = LimitedScratchAccount::new(u64::MAX);
            let context = SourceContext::charged(&account);
            let sibling = context.reserve(1, 32).unwrap();
            let requests = Cell::new(0);
            let producers = Cell::new(0);
            let consumers = Cell::new(0);
            let outcome = crate::with_typed_failure_scope(|capture| {
                let projected = run_admitted::<Infallible, _>(
                    |deliver| {
                        producers.set(producers.get() + 1);
                        deliver(&mut || {
                            consumers.set(consumers.get() + 1);
                            Ok(ControlFlow::Continue(()))
                        })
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
                );
                assert!(matches!(projected, Ok(Projection::Stopped)));
                assert_eq!(requests.get(), stopped_request);
                assert_eq!(producers.get(), usize::from(stopped_request == 6));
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
    fn admitted_visitation_keeps_first_typed_cause_stop_and_panic_release() {
        let account = LimitedScratchAccount::new(u64::MAX);
        let context = SourceContext::charged(&account);
        let sibling = context.reserve(1, 32).unwrap();
        for flow in [ControlFlow::Continue(()), ControlFlow::Break(())] {
            let outcome =
                visitation_protocol_with_context::<Infallible>(Some(&context), |deliver| {
                    deliver(&mut || Ok(flow))
                })
                .unwrap();
            assert_eq!(outcome, Projection::from(flow));
            assert_eq!(account.retained(), 32);
        }
        let error = visitation_protocol_with_context(Some(&context), |deliver| {
            assert!(
                deliver(&mut || Err(std::io::Error::new(
                    std::io::ErrorKind::UnexpectedEof,
                    "original visitor"
                )))
                .is_break()
            );
            assert!(deliver(&mut || panic!("typed stop must prevent another effect")).is_break());
            ControlFlow::Continue(())
        })
        .unwrap_err();
        let ProjectionVisitError::Visitor { source } = error else {
            panic!("original typed visitor");
        };
        assert_eq!(source.kind(), std::io::ErrorKind::UnexpectedEof);
        assert_eq!(source.to_string(), "original visitor");
        assert_eq!(account.retained(), 32);
        let panic = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _ = visitation_protocol_with_context::<Infallible>(Some(&context), |deliver| {
                deliver(&mut || panic!("visitation unwind"))
            });
        }));
        assert!(panic.is_err());
        assert_eq!(account.retained(), 32);
        assert!(projection_checkpoint().unwrap().is_continue());
        assert_eq!(
            visitation_protocol_with_context::<Infallible>(Some(&context), |deliver| deliver(
                &mut || Ok(ControlFlow::Continue(()))
            ))
            .unwrap(),
            Projection::Completed
        );
        drop(sibling);
        assert_eq!(account.retained(), 0);
    }

    #[test]
    fn admitted_typed_error_unwind_keeps_its_scope_and_grant_during_drop_reentry() {
        use std::rc::Rc;

        #[derive(Debug, thiserror::Error, bon::Builder)]
        #[error("typed visitor drop witness")]
        struct DropProbe {
            observed: Rc<Cell<bool>>,
            account: Rc<LimitedScratchAccount>,
        }

        impl Drop for DropProbe {
            fn drop(&mut self) {
                let reentered = visitation_protocol_with_context::<Infallible>(
                    Some(&SourceContext::refusing()),
                    |_| panic!("live typed failure prevents destructor work"),
                );
                self.observed.set(
                    matches!(reentered, Ok(Projection::Stopped)) && self.account.retained() > 32,
                );
            }
        }

        let account = Rc::new(LimitedScratchAccount::new(u64::MAX));
        let context = SourceContext::charged(account.as_ref());
        let sibling = context.reserve(1, 32).unwrap();
        let observed = Rc::new(Cell::new(false));
        let panic = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _ = visitation_protocol_with_context(Some(&context), |deliver| {
                assert!(
                    deliver(&mut || Err(DropProbe::builder()
                        .observed(observed.clone())
                        .account(account.clone())
                        .build()))
                    .is_break()
                );
                assert!(matches!(
                    visitation_protocol_with_context::<Infallible>(
                        Some(&SourceContext::refusing()),
                        |_| panic!("pending typed failure prevents late nested work"),
                    ),
                    Ok(Projection::Stopped)
                ));
                panic!("producer unwind after typed failure")
            });
        }));
        assert_eq!(
            panic.unwrap_err().downcast_ref::<&str>(),
            Some(&"producer unwind after typed failure")
        );
        assert!(observed.get());
        assert_eq!(account.retained(), 32);
        assert_eq!(
            visitation_protocol_with_context::<Infallible>(Some(&context), |deliver| {
                deliver(&mut || Ok(ControlFlow::Continue(())))
            })
            .unwrap(),
            Projection::Completed
        );
        drop(sibling);
        assert_eq!(account.retained(), 0);
    }
}
