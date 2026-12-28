use std::{cell::RefCell, ops::ControlFlow};

use super::construction_capacity::{ConstructionCapacity, ConstructionCapacityError};
use crate::{ScratchGrant, SourceContext};

mod sequence_capacity;

type FailureReporter<'reporter, E> = dyn Fn(&mut dyn FnMut() -> E) + 'reporter;

trait OperationAuthority<'account, E> {
    fn reporter(&self) -> Option<&FailureReporter<'_, E>>;
    fn capacity(&self) -> Option<&ConstructionCapacity<'account>>;
}

impl<'account, E, Reporter> OperationAuthority<'account, E> for Reporter
where
    Reporter: Fn(&mut dyn FnMut() -> E),
{
    fn reporter(&self) -> Option<&FailureReporter<'_, E>> {
        Some(self)
    }

    fn capacity(&self) -> Option<&ConstructionCapacity<'account>> {
        None
    }
}

impl<'account, E> OperationAuthority<'account, E> for ConstructionCapacity<'account> {
    fn reporter(&self) -> Option<&FailureReporter<'_, E>> {
        None
    }

    fn capacity(&self) -> Option<&ConstructionCapacity<'account>> {
        Some(self)
    }
}

pub(super) struct ConstructionReporter<'reporter, 'account, E> {
    pub(super) reporter: &'reporter FailureReporter<'reporter, E>,
    pub(super) capacity: &'reporter ConstructionCapacity<'account>,
}

impl<'account, E> OperationAuthority<'account, E> for ConstructionReporter<'_, 'account, E> {
    fn reporter(&self) -> Option<&FailureReporter<'_, E>> {
        Some(self.reporter)
    }

    fn capacity(&self) -> Option<&ConstructionCapacity<'account>> {
        Some(self.capacity)
    }
}

/// Original source context and any preadmitted construction destination it carries.
#[derive(Clone, Copy)]
pub struct ConstructionContext<'context, 'account, 'capacity> {
    pub(super) context: &'context SourceContext<'account>,
    pub(super) capacity: Option<&'capacity ConstructionCapacity<'account>>,
}

impl std::fmt::Debug for ConstructionContext<'_, '_, '_> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ConstructionContext")
            .field("receives_capacity", &self.capacity.is_some())
            .finish_non_exhaustive()
    }
}

impl<'context, 'account> ConstructionContext<'context, 'account, '_> {
    /// Returns the original source context without changing its authority.
    #[must_use]
    pub const fn context(self) -> &'context SourceContext<'account> {
        self.context
    }
}

/// Borrowed source authority and optional checked model-failure destination.
pub struct ModelOperation<'context, 'account, 'reporter, E> {
    context: &'context SourceContext<'account>,
    authority: Option<&'reporter (dyn OperationAuthority<'account, E> + 'reporter)>,
}

impl<E> std::fmt::Debug for ModelOperation<'_, '_, '_, E> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ModelOperation")
            .field("checked", &self.reporter().is_some())
            .finish_non_exhaustive()
    }
}

impl<'context, 'account, E> ModelOperation<'context, 'account, '_, E> {
    /// Constructs a raw operation without a checked producer destination.
    #[must_use]
    pub fn raw(context: &'context SourceContext<'account>) -> Self {
        Self {
            context,
            authority: None,
        }
    }

    /// Returns the original borrowed source context.
    #[must_use]
    pub fn context(&self) -> &'context SourceContext<'account> {
        self.context
    }

    /// Transfers a checked failure or returns the original raw failure.
    ///
    /// # Errors
    /// The original failure when no checked producer owns the operation.
    ///
    /// # Panics
    /// A reporter that asks for the failure twice.
    #[expect(clippy::expect_used, reason = "a reporter asks for the failure once")]
    pub fn fail(&self, source: E) -> Result<ControlFlow<()>, E> {
        let Some(reporter) = self.reporter() else {
            return Err(source);
        };
        let mut source = Some(source);
        reporter(&mut || {
            source
                .take()
                .expect("selected failure constructor invoked twice")
        });
        Ok(ControlFlow::Break(()))
    }

    /// Runs a local constructor while retaining its first failure through scratch release.
    ///
    /// The caller includes the callback, capture and result carriers in `bytes`.
    ///
    /// # Errors
    /// Original scratch, projection or raw model construction refusal.
    pub fn with_local_construction<T>(
        &self,
        bytes: u64,
        construct: impl FnOnce(&crate::TypedFailureCapture) -> Result<ControlFlow<(), T>, E>,
        projection: impl Fn(crate::ProjectionError) -> E,
        unreported: fn() -> E,
    ) -> Result<ControlFlow<(), T>, E> {
        self.with_prepared_local_construction(
            bytes,
            0,
            move |capture, _| construct(capture),
            projection,
            unreported,
        )
    }

    /// Retires the declared preparation on the same local scope when supported.
    ///
    /// Construction keeps its original typed cause through partial and final
    /// release. The caller admits the destination and marks preparation complete
    /// only after the preparation state is no longer live.
    ///
    /// # Errors
    /// Original scratch, projection or raw model construction refusal.
    pub fn with_prepared_local_construction<T>(
        &self,
        resident: u64,
        preparation: u64,
        construct: impl FnOnce(
            &crate::TypedFailureCapture,
            crate::LocalScratchPreparation<'_>,
        ) -> Result<ControlFlow<(), T>, E>,
        projection: impl Fn(crate::ProjectionError) -> E,
        unreported: fn() -> E,
    ) -> Result<ControlFlow<(), T>, E> {
        let mut resident_capture = None;
        let constructed = self.context.with_prepared_local_scratch(
            resident,
            preparation,
            |prepared| {
                let capture = resident_capture.insert(crate::TypedFailureCapture::new());
                let failure = match construct(capture, prepared) {
                    Ok(value) if !capture.owns_stop() => return Ok(value),
                    Ok(_) => unreported(),
                    Err(source) => source,
                };
                if !capture.owns_stop() {
                    match capture.capture() {
                        Ok(true) => {}
                        Ok(false) => return Ok(ControlFlow::Break(())),
                        Err(_) => return Err(failure),
                    }
                }
                if self.reporter().is_some() {
                    drop(resident_capture.take());
                    return self.fail(failure).map(|_| ControlFlow::Break(()));
                }
                Err(failure)
            },
            projection,
        )?;
        Ok(match constructed {
            ControlFlow::Continue(value) => value,
            ControlFlow::Break(()) => ControlFlow::Break(()),
        })
    }

    /// Lends a child operation with deferred failure mapping.
    /// The governed caller admits mapping state, deferred construction and returned storage.
    ///
    /// # Errors
    /// The mapped child failure when no checked producer owns the operation.
    ///
    /// # Panics
    /// A reporter that asks for the child failure or its mapping twice.
    #[expect(
        clippy::expect_used,
        reason = "a reporter asks for the child failure once"
    )]
    pub fn with_child<Child, Output>(
        &self,
        map: impl FnOnce(Child) -> E,
        operation: impl for<'child> FnOnce(
            &ModelOperation<'context, 'account, 'child, Child>,
        ) -> Result<ControlFlow<(), Output>, Child>,
    ) -> Result<ControlFlow<(), Output>, E> {
        if !matches!(
            crate::projection_checkpoint(),
            Ok(ControlFlow::Continue(()))
        ) {
            drop(operation);
            drop(map);
            return Ok(ControlFlow::Break(()));
        }
        let scope = self.construction_context();
        let Some(parent) = self.reporter() else {
            return match operation(&ModelOperation::raw_construction(scope)) {
                Err(source) => Err(map(source)),
                Ok(outcome) => {
                    drop(map);
                    if matches!(
                        crate::projection_checkpoint(),
                        Ok(ControlFlow::Continue(()))
                    ) {
                        Ok(outcome)
                    } else {
                        drop(outcome);
                        Ok(ControlFlow::Break(()))
                    }
                }
            };
        };
        let map = RefCell::new(Some(map));
        let outcome = {
            let reporter = |construct: &mut dyn FnMut() -> Child| {
                parent(&mut || {
                    let map = map
                        .borrow_mut()
                        .take()
                        .expect("selected failure mapper invoked twice");
                    map(construct())
                });
            };
            match ModelOperation::with_construction_reporter(scope, &reporter, operation) {
                Ok(outcome) => outcome,
                Err(source) => {
                    let mut source = Some(source);
                    reporter(&mut || {
                        source
                            .take()
                            .expect("selected failure constructor invoked twice")
                    });
                    ControlFlow::Break(())
                }
            }
        };
        drop(map.into_inner());
        if !matches!(
            crate::projection_checkpoint(),
            Ok(ControlFlow::Continue(()))
        ) {
            drop(outcome);
            return Ok(ControlFlow::Break(()));
        }
        Ok(outcome)
    }
}

impl<'context, 'account, 'reporter, E> ModelOperation<'context, 'account, 'reporter, E> {
    /// Uses the same construction destination without a checked failure reporter.
    #[must_use]
    pub fn raw_construction(scope: ConstructionContext<'context, 'account, 'reporter>) -> Self {
        Self {
            context: scope.context,
            authority: scope
                .capacity
                .map(|capacity| capacity as &dyn OperationAuthority<'_, E>),
        }
    }

    /// Borrows the original authority and construction destination for a child.
    #[must_use]
    pub fn construction_context(&self) -> ConstructionContext<'context, 'account, 'reporter> {
        ConstructionContext {
            context: self.context,
            capacity: self.authority.and_then(OperationAuthority::capacity),
        }
    }

    /// Moves an existing capacity grant into the active construction destination, if present.
    ///
    /// A refusal leaves the original grant at the caller until its value has been dropped.
    ///
    /// # Errors
    /// Original receiving or allocation refusal when no checked producer owns its report.
    pub fn retain_capacity(
        &self,
        backing: &mut Option<ScratchGrant<'account>>,
        map: fn(ConstructionCapacityError) -> E,
    ) -> Result<ControlFlow<()>, E> {
        match self.authority.and_then(OperationAuthority::capacity) {
            Some(capacity) => {
                capacity.retain(self.context, backing, |source| self.fail(map(source)))
            }
            None => Ok(ControlFlow::Continue(())),
        }
    }

    pub(super) fn reporter(&self) -> Option<&FailureReporter<'_, E>> {
        self.authority.and_then(OperationAuthority::reporter)
    }

    pub(super) fn checked<Reporter>(
        context: &'context SourceContext<'account>,
        reporter: &'reporter Reporter,
    ) -> Self
    where
        Reporter: Fn(&mut dyn FnMut() -> E),
    {
        Self {
            context,
            authority: Some(reporter),
        }
    }

    pub(super) fn with_construction_reporter<Reporter, Output>(
        scope: ConstructionContext<'context, 'account, '_>,
        reporter: &Reporter,
        operation: impl for<'local> FnOnce(&ModelOperation<'context, 'account, 'local, E>) -> Output,
    ) -> Output
    where
        Reporter: Fn(&mut dyn FnMut() -> E),
    {
        match scope.capacity {
            Some(capacity) => {
                let authority = ConstructionReporter { reporter, capacity };
                operation(&ModelOperation {
                    context: scope.context,
                    authority: Some(&authority),
                })
            }
            None => operation(&ModelOperation::checked(scope.context, reporter)),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{
        cell::{Cell, RefCell},
        io,
        ops::ControlFlow,
    };

    use super::ModelOperation;
    use crate::source::test_support::DropAction;
    use crate::{
        SelectedFailure, SourceContext, TypedFailureBoundaryError, select_failure,
        with_typed_failure_scope,
    };

    struct Output<'a>(&'a Cell<bool>);
    impl Drop for Output<'_> {
        fn drop(&mut self) {
            self.0.set(true);
        }
    }

    #[test]
    fn raw_operation_returns_its_original_failure() {
        let context = SourceContext::refusing();
        let operation = ModelOperation::raw(&context);
        assert!(
            matches!(operation.fail(io::Error::from(io::ErrorKind::InvalidData)),
            Err(source) if source.kind() == io::ErrorKind::InvalidData)
        );
    }

    #[test]
    fn local_construction_selects_its_failure_before_original_scratch_release() {
        #[derive(Debug, Default)]
        struct Account(Cell<u64>);

        impl crate::ScratchAccount for Account {
            fn reserve(
                &self,
                count: u64,
                element_size: u64,
            ) -> Result<crate::SourceScratchReceipt, crate::ScratchRefusal> {
                self.0.set(count * element_size);
                Ok(crate::SourceScratchReceipt::raw())
            }

            fn release(&self, _: crate::ReleaseToken, count: u64, element_size: u64) {
                assert_eq!(self.0.replace(0), count * element_size);
                assert!(matches!(
                    crate::projection_checkpoint(),
                    Ok(ControlFlow::Break(()))
                ));
            }

            fn admit_entries(&self, _: u64) -> Result<(), crate::ScratchRefusal> {
                Ok(())
            }
        }

        let account = Account::default();
        let context = SourceContext::charged(&account);
        let operation = ModelOperation::raw(&context);
        let bytes = size_of::<crate::TypedFailureCapture>() as u64;
        let outcome = operation.with_local_construction::<()>(
            bytes,
            |_| Err(io::Error::from(io::ErrorKind::InvalidData)),
            io::Error::other,
            || io::Error::from(io::ErrorKind::InvalidInput),
        );
        assert!(matches!(outcome, Err(source) if source.kind() == io::ErrorKind::InvalidData));
        assert_eq!(account.0.get(), 0);
        assert!(matches!(
            crate::projection_checkpoint(),
            Ok(ControlFlow::Continue(()))
        ));
    }

    #[test]
    fn raw_child_failure_is_mapped_to_its_parent() {
        let context = SourceContext::refusing();
        let operation = ModelOperation::raw(&context);
        let mapped = Cell::new(0);
        let outcome: Result<ControlFlow<(), ()>, io::Error> = operation.with_child(
            |source: io::Error| {
                mapped.set(mapped.get() + 1);
                source
            },
            |child| child.fail(io::Error::from(io::ErrorKind::InvalidData)),
        );
        assert_eq!(mapped.get(), 1);
        assert!(matches!(outcome, Err(source) if source.kind() == io::ErrorKind::InvalidData));
    }

    #[test]
    fn child_mapping_cannot_replace_the_selected_failure_on_reentry() {
        let context = SourceContext::refusing();
        let selected = RefCell::new(None);
        let mapped = Cell::new(0);
        let outcome = with_typed_failure_scope(|capture| {
            let reporter = |construct: &mut dyn FnMut() -> io::Error| {
                select_failure(capture, &selected, construct);
            };
            let operation = ModelOperation::checked(&context, &reporter);
            let outcome = operation.with_child(
                |source: io::Error| {
                    mapped.set(mapped.get() + 1);
                    assert!(matches!(
                        operation.fail(io::Error::from(io::ErrorKind::AlreadyExists)),
                        Ok(ControlFlow::Break(()))
                    ));
                    source
                },
                |child| child.fail(io::Error::from(io::ErrorKind::InvalidData)),
            );
            assert!(matches!(outcome, Ok(ControlFlow::Break(()))));
            let Some(SelectedFailure::Failure(source)) = selected.borrow_mut().take() else {
                panic!("original failure was not selected");
            };
            Err::<(), _>(source)
        });
        assert_eq!(mapped.get(), 1);
        assert!(
            matches!(outcome, Err(TypedFailureBoundaryError::Operation(source))
            if source.kind() == io::ErrorKind::InvalidData)
        );
    }

    #[test]
    fn checked_success_retires_mapper_before_exposing_output() {
        let context = SourceContext::refusing();
        let selected = RefCell::new(None);
        let attempted = Cell::new(false);
        let dropped = Cell::new(false);
        let outcome = with_typed_failure_scope(|capture| {
            let reporter = |construct: &mut dyn FnMut() -> io::Error| {
                select_failure(capture, &selected, construct);
            };
            let operation = ModelOperation::checked(&context, &reporter);
            let guard = DropAction(Some(|| {
                attempted.set(true);
                assert!(matches!(
                    operation.fail(io::Error::from(io::ErrorKind::InvalidData)),
                    Ok(ControlFlow::Break(()))
                ));
            }));
            let result = operation.with_child(
                move |source: io::Error| {
                    let _ = &guard;
                    source
                },
                |_| {
                    Ok(ControlFlow::Continue(DropAction(Some(|| {
                        dropped.set(true);
                        assert!(matches!(
                            operation.fail(io::Error::from(io::ErrorKind::AlreadyExists)),
                            Ok(ControlFlow::Break(()))
                        ));
                        crate::traversal::root_scope::record_fault(
                            crate::ProjectionError::ZeroRoot,
                        );
                        assert!(matches!(
                            crate::projection_checkpoint(),
                            Ok(ControlFlow::Break(()))
                        ));
                    }))))
                },
            );
            assert!(matches!(result, Ok(ControlFlow::Break(()))));
            assert!(attempted.get());
            assert!(dropped.get());
            let Some(SelectedFailure::Failure(source)) = selected.borrow_mut().take() else {
                panic!("mapper retirement failure was not selected");
            };
            Err::<(), _>(source)
        });
        assert!(
            matches!(outcome, Err(TypedFailureBoundaryError::Operation(source))
            if source.kind() == io::ErrorKind::InvalidData)
        );
    }

    #[test]
    fn raw_success_retires_mapper_before_exposing_output_to_an_ambient_stop() {
        let context = SourceContext::refusing();
        let attempted = Cell::new(false);
        let dropped = Cell::new(false);
        let outcome = with_typed_failure_scope(|capture| {
            let guard = DropAction(Some(|| {
                attempted.set(true);
                assert_eq!(capture.capture(), Ok(true));
            }));
            let operation = ModelOperation::<io::Error>::raw(&context);
            let result = operation.with_child(
                move |source: io::Error| {
                    let _ = &guard;
                    source
                },
                |_| Ok(ControlFlow::Continue(Output(&dropped))),
            );
            assert!(matches!(result, Ok(ControlFlow::Break(()))));
            assert!(attempted.get());
            assert!(dropped.get());
            Err::<(), _>(io::Error::from(io::ErrorKind::Interrupted))
        });
        assert!(
            matches!(outcome, Err(TypedFailureBoundaryError::Operation(source))
            if source.kind() == io::ErrorKind::Interrupted)
        );
    }

    #[test]
    fn raw_mapper_retirement_preserves_the_ambient_protocol_fault() {
        let _scope = crate::traversal::root_scope::RootScope::enter();
        let context = SourceContext::refusing();
        let attempted = Cell::new(false);
        let dropped = Cell::new(false);
        let guard = DropAction(Some(|| {
            attempted.set(true);
            crate::traversal::root_scope::record_fault(crate::ProjectionError::ZeroRoot);
        }));
        let operation = ModelOperation::<io::Error>::raw(&context);
        let result = operation.with_child(
            move |source: io::Error| {
                let _ = &guard;
                source
            },
            |_| Ok(ControlFlow::Continue(Output(&dropped))),
        );
        assert!(matches!(result, Ok(ControlFlow::Break(()))));
        assert!(attempted.get());
        assert!(dropped.get());
        assert!(matches!(
            crate::projection_checkpoint(),
            Err(crate::ProjectionError::ZeroRoot)
        ));
    }

    #[test]
    fn checked_mapper_preserves_a_protocol_fault_before_its_later_failure() {
        let _scope = crate::traversal::root_scope::RootScope::enter();
        let context = SourceContext::refusing();
        let selected = RefCell::new(None);
        let attempted = Cell::new(false);
        let dropped = Cell::new(false);
        let outcome = with_typed_failure_scope(|capture| {
            let reporter = |construct: &mut dyn FnMut() -> io::Error| {
                select_failure(capture, &selected, construct);
            };
            let operation = ModelOperation::checked(&context, &reporter);
            let guard = DropAction(Some(|| {
                crate::traversal::root_scope::record_fault(crate::ProjectionError::ZeroRoot);
                attempted.set(true);
                assert!(matches!(
                    operation.fail(io::Error::from(io::ErrorKind::InvalidData)),
                    Ok(ControlFlow::Break(()))
                ));
            }));
            let result = operation.with_child(
                move |source: io::Error| {
                    let _ = &guard;
                    source
                },
                |_| Ok(ControlFlow::Continue(Output(&dropped))),
            );
            assert!(matches!(result, Ok(ControlFlow::Break(()))));
            assert!(attempted.get());
            assert!(dropped.get());
            assert!(matches!(
                selected.borrow().as_ref(),
                Some(SelectedFailure::Source(_))
            ));
            Ok::<(), io::Error>(())
        });
        assert!(outcome.is_ok());
        assert!(matches!(
            crate::projection_checkpoint(),
            Err(crate::ProjectionError::ZeroRoot)
        ));
    }

    #[test]
    fn consumer_stop_remains_neutral_after_mapper_retirement() {
        let context = SourceContext::refusing();
        let retired = Cell::new(false);
        let guard = DropAction(Some(|| retired.set(true)));
        let operation = ModelOperation::<io::Error>::raw(&context);
        let result: Result<ControlFlow<(), ()>, io::Error> = operation.with_child(
            move |source: io::Error| {
                let _ = &guard;
                source
            },
            |_| Ok(ControlFlow::Break(())),
        );
        assert!(matches!(result, Ok(ControlFlow::Break(()))));
        assert!(retired.get());
        assert!(matches!(
            crate::projection_checkpoint(),
            Ok(ControlFlow::Continue(()))
        ));
    }

    #[test]
    fn checked_consumer_stop_remains_neutral_after_mapper_retirement() {
        let context = SourceContext::refusing();
        let retired = Cell::new(false);
        let selected = RefCell::<Option<SelectedFailure<io::Error>>>::new(None);
        let outcome = with_typed_failure_scope(|capture| {
            let reporter = |construct: &mut dyn FnMut() -> io::Error| {
                select_failure(capture, &selected, construct);
            };
            let operation = ModelOperation::checked(&context, &reporter);
            let guard = DropAction(Some(|| retired.set(true)));
            let result: Result<ControlFlow<(), ()>, io::Error> = operation.with_child(
                move |source: io::Error| {
                    let _ = &guard;
                    source
                },
                |_| Ok(ControlFlow::Break(())),
            );
            assert!(matches!(result, Ok(ControlFlow::Break(()))));
            assert!(retired.get());
            assert!(selected.borrow().is_none());
            assert!(matches!(
                crate::projection_checkpoint(),
                Ok(ControlFlow::Continue(()))
            ));
            Ok::<(), io::Error>(())
        });
        assert!(outcome.is_ok());
    }

    #[test]
    fn prior_typed_stop_prevents_child_invocation() {
        let context = SourceContext::refusing();
        let called = Cell::new(false);
        let retired = Cell::new(false);
        let outcome = with_typed_failure_scope(|capture| {
            assert_eq!(capture.capture(), Ok(true));
            let guard = DropAction(Some(|| retired.set(true)));
            let operation = ModelOperation::<io::Error>::raw(&context);
            let result: Result<ControlFlow<(), ()>, io::Error> = operation.with_child(
                move |source: io::Error| {
                    let _ = &guard;
                    source
                },
                |_| {
                    called.set(true);
                    Ok(ControlFlow::Continue(()))
                },
            );
            assert!(matches!(result, Ok(ControlFlow::Break(()))));
            assert!(!called.get());
            assert!(retired.get());
            Err::<(), _>(io::Error::from(io::ErrorKind::Interrupted))
        });
        assert!(
            matches!(outcome, Err(TypedFailureBoundaryError::Operation(source))
            if source.kind() == io::ErrorKind::Interrupted)
        );
    }

    #[test]
    fn mapper_unwind_preserves_its_captured_stop() {
        let context = SourceContext::refusing();
        let attempted = Cell::new(false);
        let outcome = with_typed_failure_scope(|capture| {
            let guard = DropAction(Some(|| {
                attempted.set(true);
                assert_eq!(capture.capture(), Ok(true));
            }));
            let operation = ModelOperation::<io::Error>::raw(&context);
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let _: Result<ControlFlow<(), ()>, io::Error> = operation.with_child(
                    move |source: io::Error| {
                        let _ = &guard;
                        source
                    },
                    |_| panic!("child unwind"),
                );
            }));
            assert!(result.is_err());
            assert!(attempted.get());
            assert!(matches!(
                crate::projection_checkpoint(),
                Ok(ControlFlow::Break(()))
            ));
            Err::<(), _>(io::Error::from(io::ErrorKind::Interrupted))
        });
        assert!(
            matches!(outcome, Err(TypedFailureBoundaryError::Operation(source))
            if source.kind() == io::ErrorKind::Interrupted)
        );
    }

    #[test]
    fn checked_mapper_unwind_keeps_its_selected_failure() {
        let context = SourceContext::refusing();
        let attempted = Cell::new(false);
        let selected = RefCell::new(None);
        let outcome = with_typed_failure_scope(|capture| {
            let reporter = |construct: &mut dyn FnMut() -> io::Error| {
                select_failure(capture, &selected, construct);
            };
            let operation = ModelOperation::checked(&context, &reporter);
            let guard = DropAction(Some(|| {
                attempted.set(true);
                assert!(matches!(
                    operation.fail(io::Error::from(io::ErrorKind::InvalidData)),
                    Ok(ControlFlow::Break(()))
                ));
            }));
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let _: Result<ControlFlow<(), ()>, io::Error> = operation.with_child(
                    move |source: io::Error| {
                        let _ = &guard;
                        source
                    },
                    |_| panic!("child unwind"),
                );
            }));
            assert!(result.is_err());
            assert!(attempted.get());
            let Some(SelectedFailure::Failure(source)) = selected.borrow_mut().take() else {
                panic!("unwinding mapper failure was not selected");
            };
            Err::<(), _>(source)
        });
        assert!(
            matches!(outcome, Err(TypedFailureBoundaryError::Operation(source))
            if source.kind() == io::ErrorKind::InvalidData)
        );
    }
}
