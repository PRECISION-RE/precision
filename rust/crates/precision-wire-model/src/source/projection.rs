use std::ops::ControlFlow;

use super::{SourceValue, SourceVisitor};
use crate::traversal::root_protocol::{
    admit_located_return, child_outcome, local_node_root_bytes, run_local_node_root,
};
use crate::traversal::root_scope::Located;
use crate::{Projection, ProjectionError};

mod bootstrap;
mod producer;

pub use bootstrap::SourceProjectionBootstrap;

/// Delivers one source root through the common checked callback protocol.
///
/// # Errors
/// Producer protocol violations, including nested projection faults.
pub fn project_source<S: SourceValue + ?Sized>(
    source: &S,
    consumer: &mut SourceVisitor<'_>,
) -> Result<Projection, ProjectionError> {
    project_source_located(source, consumer).map_err(|located| located.cause)
}

/// Delivers one source root with protocol state admitted by the original account.
///
/// The caller retains its source and consumer, and admits the bootstrap factory and returned result storage.
///
/// # Errors
/// Original workspace refusal or producer protocol violation.
pub fn project_source_in<S: SourceValue + ?Sized>(
    bootstrap: SourceProjectionBootstrap<'_, '_, S>,
    source: &S,
    consumer: &mut SourceVisitor<'_>,
) -> Result<Projection, ProjectionError> {
    source_operation_in(bootstrap, source, consumer).map_err(|located| located.cause)
}

/// Delivers one source root through the locally admitted protocol when the original account supports it.
///
/// The caller holds the consumer and its typed outcome throughout the operation. `None` leaves
/// the source untouched and lets the caller prepare the owned protocol under the same account.
///
/// # Errors
/// Original workspace refusal or producer protocol violation.
pub fn try_project_local_source<S: SourceValue + ?Sized>(
    context: &crate::SourceContext<'_>,
    source: &S,
    consumer: &mut SourceVisitor<'_>,
) -> Result<Option<Projection>, ProjectionError> {
    let Some(progress) = context.local_source_checkpoint()? else {
        return Ok(None);
    };
    if progress.is_break() {
        return Ok(Some(Projection::Stopped));
    }
    let _scope = crate::traversal::root_scope::RootScope::enter();
    let bytes = local_source_root_bytes().and_then(|bytes| {
        crate::checked_workspace_size(
            bytes,
            &[
                size_of::<&S>(),
                size_of::<&mut SourceVisitor<'_>>(),
                size_of::<&crate::SourceContext<'_>>(),
                size_of::<crate::SourceNode<'_>>(),
                size_of::<Result<Projection, ProjectionError>>(),
                size_of::<Result<ControlFlow<(), Projection>, ProjectionError>>(),
            ],
        )
    })?;
    let projected = context.with_local_scratch(
        bytes,
        || {
            if context.require_local_source_checkpoint()?.is_break() {
                return Ok(Projection::Stopped);
            }
            let projected = project_source(source, &mut |node| match context
                .require_local_source_checkpoint()
            {
                Ok(ControlFlow::Continue(())) => consumer(node),
                Ok(ControlFlow::Break(())) => ControlFlow::Break(()),
                Err(source) => child_outcome(Err(source)),
            })
            .map_err(crate::traversal::root_scope::record_fault)?;
            match context.require_local_source_checkpoint()? {
                ControlFlow::Continue(()) => Ok(projected),
                ControlFlow::Break(()) => Ok(Projection::Stopped),
            }
        },
        std::convert::identity,
    )?;
    Ok(Some(
        projected.continue_value().unwrap_or(Projection::Stopped),
    ))
}

/// Delivers one source root, keeping the occurrence of a fault for the value boundary.
pub(crate) fn project_source_located<S: SourceValue + ?Sized>(
    source: &S,
    consumer: &mut SourceVisitor<'_>,
) -> Result<Projection, Located> {
    source_operation(source, consumer)
}

/// Preserves the original located fault through an admitted source entrance.
pub(crate) fn project_source_located_in<S: SourceValue + ?Sized>(
    bootstrap: SourceProjectionBootstrap<'_, '_, S>,
    source: &S,
    consumer: &mut SourceVisitor<'_>,
) -> Result<Projection, Located> {
    source_operation_in(bootstrap, source, consumer)
}

fn source_operation<S: SourceValue + ?Sized>(
    source: &S,
    consumer: &mut SourceVisitor<'_>,
) -> Result<Projection, Located> {
    run_local_node_root(|root| {
        source.visit_source_root(&mut |node| root.deliver_admitted(|| consumer(node)))
    })
}

pub(in crate::source) fn local_source_root_bytes() -> Result<u64, ProjectionError> {
    local_node_root_bytes::<SourceVisitor<'_>>(0)
}

fn source_operation_in<S: SourceValue + ?Sized>(
    bootstrap: SourceProjectionBootstrap<'_, '_, S>,
    source: &S,
    consumer: &mut SourceVisitor<'_>,
) -> Result<Projection, Located> {
    let context = bootstrap.context();
    let _scope = crate::traversal::root_scope::RootScope::enter();
    let ControlFlow::Continue(return_reservation) =
        admit_located_return::<std::convert::Infallible>(Some(context))?
    else {
        return Ok(Projection::Stopped);
    };
    let ControlFlow::Continue(mut preparation) =
        super::root_projection_preparation::RootProjectionPreparation::new(context)?
    else {
        return Ok(Projection::Stopped);
    };
    let delivery_bytes =
        producer::delivery_bytes().map_err(crate::traversal::root_scope::record_located)?;
    drop(bootstrap);
    if crate::traversal::projection_checkpoint_located()?.is_break() {
        return Ok(Projection::Stopped);
    }
    if preparation.finish_construction()?.is_break() {
        return Ok(Projection::Stopped);
    }
    preparation.project(
        (source, consumer),
        producer::produce::<S>,
        delivery_bytes,
        return_reservation,
    )
}

/// Forwards a nested source and retains its protocol fault for the enclosing projection.
pub fn visit_source_child<S: SourceValue + ?Sized>(
    source: &S,
    visitor: &mut SourceVisitor<'_>,
) -> ControlFlow<()> {
    child_outcome(project_source(source, visitor))
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::ops::ControlFlow;

    use super::*;
    use crate::SourceContext;
    use crate::source::test_support::LimitedScratchAccount;

    #[derive(Debug)]
    struct Source<'a>(&'a Cell<usize>);

    impl SourceValue for Source<'_> {
        fn visit_source_root(&self, visitor: &mut SourceVisitor<'_>) -> ControlFlow<()> {
            self.0.set(self.0.get() + 1);
            visitor(crate::SourceNode::Null)
        }
    }

    #[test]
    fn source_bootstrap_refusal_precedes_the_producer_and_preserves_sibling() {
        let account = LimitedScratchAccount::new(1);
        let context = SourceContext::charged(&account);
        let sibling = context.reserve(1, 1).unwrap();
        let calls = Cell::new(0);
        let outcome = SourceProjectionBootstrap::<Source<'_>>::new(&context);
        assert!(matches!(outcome, Err(ProjectionError::Scratch(_))));
        assert_eq!(calls.get(), 0);
        assert_eq!(account.retained(), 1);
        drop(sibling);
        assert_eq!(account.retained(), 0);
    }

    #[test]
    fn bootstrap_factory_admits_the_exact_original_account_boundary() {
        let caller = SourceProjectionBootstrap::<Source<'_>>::factory_bytes().unwrap();
        let bootstrap = super::super::root_projection_preparation::bootstrap_bytes(
            producer::produce::<Source<'_>>,
        )
        .unwrap()
            + size_of::<SourceProjectionBootstrap<'_, '_, Source<'_>>>() as u64
            + size_of::<SourceProjectionBootstrap<'_, '_, Source<'_>>>() as u64;
        for limit in [1 + caller + bootstrap - 1, 1 + caller + bootstrap] {
            let account = LimitedScratchAccount::new(limit);
            let context = SourceContext::charged(&account);
            let sibling = context.reserve(1, 1).unwrap();
            let caller_frame = context.reserve(1, caller).unwrap();
            let result = SourceProjectionBootstrap::<Source<'_>>::new(&context);
            if limit == 1 + caller + bootstrap {
                let ControlFlow::Continue(owner) = result.unwrap() else {
                    panic!("unexpected bootstrap stop")
                };
                assert_eq!(account.retained(), limit);
                drop(owner);
            } else {
                assert!(matches!(result, Err(ProjectionError::Scratch(_))));
            }
            assert_eq!(account.retained(), 1 + caller);
            drop(caller_frame);
            assert_eq!(account.retained(), 1);
            drop(sibling);
            assert_eq!(account.retained(), 0);
        }
    }

    #[test]
    fn return_admission_refusal_precedes_source_and_consumer_effects() {
        let caller = SourceProjectionBootstrap::<Source<'_>>::factory_bytes().unwrap();
        let bootstrap = super::super::root_projection_preparation::bootstrap_bytes(
            producer::produce::<Source<'_>>,
        )
        .unwrap()
            + size_of::<SourceProjectionBootstrap<'_, '_, Source<'_>>>() as u64
            + size_of::<SourceProjectionBootstrap<'_, '_, Source<'_>>>() as u64;
        let account = LimitedScratchAccount::new(1 + caller + bootstrap);
        let context = SourceContext::charged(&account);
        let sibling = context.reserve(1, 1).unwrap();
        let caller_frame = context.reserve(1, caller).unwrap();
        let ControlFlow::Continue(owner) = SourceProjectionBootstrap::new(&context).unwrap() else {
            panic!("unexpected bootstrap stop")
        };
        let calls = Cell::new(0);
        let result = project_source_in(owner, &Source(&calls), &mut |_| {
            panic!("consumer must not run after return admission refusal")
        });
        assert!(matches!(result, Err(ProjectionError::Scratch(_))));
        assert_eq!(calls.get(), 0);
        assert_eq!(
            account.refusal().map(|(retained, _)| retained),
            Some(1 + caller + bootstrap)
        );
        assert_eq!(account.retained(), 1 + caller);
        drop(caller_frame);
        assert_eq!(account.retained(), 1);
        drop(sibling);
        assert_eq!(account.retained(), 0);
    }

    #[test]
    fn admitted_source_stops_when_callback_storage_release_captures_a_failure() {
        use crate::{ReleaseToken, ScratchAccount, ScratchRefusal};

        #[derive(Debug, bon::Builder)]
        #[builder(start_fn(vis = ""), builder_type(vis = ""))]
        struct ReleaseStop<'scope> {
            capture: &'scope crate::TypedFailureCapture,
            #[builder(default)]
            armed: Cell<bool>,
            #[builder(default)]
            attempted: Cell<bool>,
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
                if self.armed.replace(false) {
                    self.attempted.set(true);
                    assert_eq!(self.capture.capture(), Ok(true));
                }
            }

            fn admit_entries(&self, _: u64) -> Result<(), ScratchRefusal> {
                Ok(())
            }
        }

        let outcome = crate::with_typed_failure_scope(|capture| {
            let account = ReleaseStop::builder().capture(capture).build();
            let context = SourceContext::charged(&account);
            let calls = Cell::new(0);
            let caller_bytes = SourceProjectionBootstrap::<Source<'_>>::factory_bytes().unwrap();
            let caller_frame = context.reserve(1, caller_bytes).unwrap();
            let ControlFlow::Continue(bootstrap) =
                SourceProjectionBootstrap::new(&context).unwrap()
            else {
                panic!("unexpected bootstrap stop")
            };
            let result = project_source_in(bootstrap, &Source(&calls), &mut |_| {
                account.armed.set(true);
                ControlFlow::Continue(())
            });
            assert!(matches!(result, Ok(Projection::Stopped)));
            assert_eq!(calls.get(), 1);
            assert!(account.attempted.get());
            drop(caller_frame);
            Err::<(), _>(std::io::Error::from(std::io::ErrorKind::Interrupted))
        });
        assert!(
            matches!(outcome, Err(crate::TypedFailureBoundaryError::Operation(source)) if source.kind() == std::io::ErrorKind::Interrupted)
        );
    }

    #[test]
    fn admitted_source_stops_at_the_preparation_handoff_before_the_provider() {
        // Caller, return, construction and invocation grants coexist at this handoff.
        const LIVE_HANDOFF_GRANTS: usize = 4;

        let outcome = crate::with_typed_failure_scope(|capture| {
            let account =
                crate::source::test_support::GrantCountStop::new(capture, LIVE_HANDOFF_GRANTS);
            let context = SourceContext::charged(&account);
            let calls = Cell::new(0);
            let caller_bytes = SourceProjectionBootstrap::<Source<'_>>::factory_bytes().unwrap();
            let caller_frame = context.reserve(1, caller_bytes).unwrap();
            let ControlFlow::Continue(bootstrap) =
                SourceProjectionBootstrap::new(&context).unwrap()
            else {
                panic!("unexpected bootstrap stop")
            };
            let result = project_source_in(bootstrap, &Source(&calls), &mut |_| {
                panic!("stopped source consumer")
            });
            assert!(matches!(result, Ok(Projection::Stopped)));
            assert_eq!(calls.get(), 0);
            assert!(account.attempted());
            assert_eq!(account.live(), 1);
            drop(caller_frame);
            assert_eq!(account.live(), 0);
            Err::<(), _>(std::io::Error::from(std::io::ErrorKind::Interrupted))
        });
        assert!(
            matches!(outcome, Err(crate::TypedFailureBoundaryError::Operation(source)) if source.kind() == std::io::ErrorKind::Interrupted)
        );
    }

    #[test]
    fn admitted_source_stops_at_bootstrap_release_before_the_provider() {
        // Caller, bootstrap, return, construction and invocation grants coexist at this handoff.
        const LIVE_BOOTSTRAP_GRANTS: usize = 5;

        let outcome = crate::with_typed_failure_scope(|capture| {
            let account =
                crate::source::test_support::GrantCountStop::new(capture, LIVE_BOOTSTRAP_GRANTS);
            let context = SourceContext::charged(&account);
            let calls = Cell::new(0);
            let caller_bytes = SourceProjectionBootstrap::<Source<'_>>::factory_bytes().unwrap();
            let caller_frame = context.reserve(1, caller_bytes).unwrap();
            let ControlFlow::Continue(bootstrap) =
                SourceProjectionBootstrap::new(&context).unwrap()
            else {
                panic!("unexpected bootstrap stop")
            };
            let result = project_source_in(bootstrap, &Source(&calls), &mut |_| {
                panic!("stopped source consumer")
            });
            assert!(matches!(result, Ok(Projection::Stopped)));
            assert_eq!(calls.get(), 0);
            assert!(account.attempted());
            assert_eq!(account.live(), 1);
            drop(caller_frame);
            assert_eq!(account.live(), 0);
            Err::<(), _>(std::io::Error::from(std::io::ErrorKind::Interrupted))
        });
        assert!(
            matches!(outcome, Err(crate::TypedFailureBoundaryError::Operation(source)) if source.kind() == std::io::ErrorKind::Interrupted)
        );
    }
}
