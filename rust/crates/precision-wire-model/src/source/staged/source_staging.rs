use std::ops::ControlFlow;

use crate::traversal::root_protocol::{
    try_root_protocol_from_state_in, try_root_protocol_with_context,
};
use crate::{Projection, ProjectionError, SourceContext, SourceValue, StagedSource};

mod producer;

pub(in crate::source) fn caller_support_bytes() -> Result<u64, ProjectionError> {
    const {
        crate::source::workspace_size::checked_workspace_size(
            0,
            &[
                size_of::<crate::TypedFailureCapture>(),
                size_of::<Result<Projection, crate::TypedFailureBoundaryError<ProjectionError>>>(),
                size_of::<Result<Projection, ProjectionError>>(),
                size_of::<Result<Projection, ProjectionError>>(),
            ],
        )
    }
}

/// Prepares format representation through the shared checked delivery protocol.
///
/// # Errors
/// Original preparation, replay or scoped producer refusal.
pub fn stage_source<S: SourceValue + ?Sized>(
    source: &S,
    visitor: &mut dyn for<'scope> FnMut(StagedSource<'scope>) -> ControlFlow<()>,
) -> Result<Projection, ProjectionError> {
    stage_source_operation(None, source, visitor)
}

pub(in crate::source) fn stage_source_in<S: SourceValue + ?Sized>(
    context: &SourceContext<'_>,
    source: &S,
    visitor: &mut dyn for<'scope> FnMut(StagedSource<'scope>) -> ControlFlow<()>,
) -> Result<Projection, ProjectionError> {
    match context.local_source_checkpoint()? {
        Some(ControlFlow::Continue(())) => stage_source_locally(context, source, visitor),
        Some(ControlFlow::Break(())) => Ok(Projection::Stopped),
        None => stage_source_operation(Some(context), source, visitor),
    }
}

pub(in crate::source) fn stage_source_locally<S: SourceValue + ?Sized>(
    context: &SourceContext<'_>,
    source: &S,
    visitor: &mut dyn for<'scope> FnMut(StagedSource<'scope>) -> ControlFlow<()>,
) -> Result<Projection, ProjectionError> {
    use crate::TypedFailureCapture;
    use crate::traversal::root_protocol::{local_root_workspace_bytes, try_root_protocol_located};
    use crate::traversal::root_scope::{RootScope, record_fault};
    use std::{cell::Cell, convert::Infallible};

    let _scope = RootScope::enter();
    let delivery = u64::try_from(producer::delivery_bytes()?)
        .map_err(|_| record_fault(ProjectionError::WorkspaceSizeOverflow))?;
    let bytes = local_root_workspace_bytes::<Infallible>()
        .and_then(|root| {
            root.checked_add(delivery)
                .ok_or(ProjectionError::WorkspaceSizeOverflow)
        })
        .and_then(|bytes| {
            crate::checked_workspace_size(
                bytes,
                &[
                    size_of::<RootScope>(),
                    size_of::<Option<TypedFailureCapture>>(),
                    size_of::<Cell<Option<ProjectionError>>>(),
                    size_of::<(
                        &SourceContext<'_>,
                        &S,
                        &mut dyn FnMut(StagedSource<'_>) -> ControlFlow<()>,
                    )>(),
                    size_of::<(
                        &S,
                        &mut dyn FnMut(StagedSource<'_>) -> ControlFlow<()>,
                        &TypedFailureCapture,
                        &Cell<Option<ProjectionError>>,
                    )>(),
                    size_of::<Result<Projection, ProjectionError>>(),
                    size_of::<Result<ControlFlow<(), Projection>, ProjectionError>>(),
                    size_of::<Result<Option<ControlFlow<()>>, ProjectionError>>(),
                ],
            )
        })
        .map_err(record_fault)?;
    let mut capture = None;
    let projected = context.with_local_scratch(
        bytes,
        || {
            let capture = capture.insert(TypedFailureCapture::new());
            if context
                .require_local_source_checkpoint()
                .map_err(record_fault)?
                .is_break()
            {
                return Ok(Projection::Stopped);
            }
            let selected = Cell::new(None);
            let mut consume =
                |source: StagedSource<'_>| match context.require_local_source_checkpoint() {
                    Ok(ControlFlow::Continue(())) => visitor(source),
                    Ok(ControlFlow::Break(())) => ControlFlow::Break(()),
                    Err(source) => {
                        record_fault(source);
                        ControlFlow::Break(())
                    }
                };
            let projected = try_root_protocol_located(producer::produce((
                source,
                &mut consume,
                capture,
                &selected,
            )));
            if let Some(source) = selected.take() {
                return Err(source);
            }
            match projected.map_err(|located| located.cause)? {
                Ok(projected) => Ok(projected),
                Err(never) => match never {},
            }
        },
        std::convert::identity,
    )?;
    Ok(match projected {
        ControlFlow::Continue(output) => output,
        ControlFlow::Break(()) => Projection::Stopped,
    })
}

fn stage_source_operation<S: SourceValue + ?Sized>(
    context: Option<&SourceContext<'_>>,
    source: &S,
    visitor: &mut dyn for<'scope> FnMut(StagedSource<'scope>) -> ControlFlow<()>,
) -> Result<Projection, ProjectionError> {
    let _scope = context.map(|_| crate::traversal::root_scope::RootScope::enter());
    if let Some(context) = context {
        if crate::projection_checkpoint()?.is_break() {
            return Ok(Projection::Stopped);
        }
        let bytes = bootstrap_bytes().map_err(crate::traversal::root_scope::record_fault)?;
        let bootstrap = context
            .reserve(1, bytes)
            .map_err(|source| crate::traversal::root_scope::record_fault(source.into()));
        if crate::projection_checkpoint()?.is_break() {
            return Ok(Projection::Stopped);
        }
        let bootstrap = bootstrap?;
        let ControlFlow::Continue(return_reservation) =
            crate::traversal::root_protocol::admit_located_return::<std::convert::Infallible>(
                Some(context),
            )
            .map_err(|located| located.cause)?
        else {
            return Ok(Projection::Stopped);
        };
        return stage_source_admitted(context, source, visitor, return_reservation, bootstrap);
    }
    let ControlFlow::Continue(_return_reservation) =
        crate::traversal::root_protocol::admit_return::<ProjectionError>(context)
            .map_err(|located| located.cause)?
    else {
        return Ok(Projection::Stopped);
    };
    try_root_protocol_with_context(context, |deliver| {
        source
            .visit_staged_source_root(&mut |node| deliver(&mut || visitor(StagedSource::new(node))))
    })?
}

fn bootstrap_bytes() -> Result<u64, ProjectionError> {
    let return_bootstrap = crate::source::root_projection_preparation::return_bootstrap_bytes()?;
    let components = const {
        crate::source::workspace_size::checked_workspace_size(
            0,
            &[
                size_of::<Result<u64, ProjectionError>>(),
                size_of::<Result<crate::ScratchGrant<'_>, crate::ScratchRefusal>>(),
                size_of::<Result<crate::ScratchGrant<'_>, ProjectionError>>(),
                size_of::<crate::ScratchGrant<'_>>(),
                size_of::<crate::ScratchGrant<'_>>(),
            ],
        )
    }?;
    return_bootstrap
        .checked_add(components)
        .ok_or(ProjectionError::WorkspaceSizeOverflow)
}

fn stage_source_admitted<'account, S: SourceValue + ?Sized>(
    context: &SourceContext<'account>,
    source: &S,
    visitor: &mut dyn for<'scope> FnMut(StagedSource<'scope>) -> ControlFlow<()>,
    return_reservation: Option<crate::ScopedSourceScratchReceipt<'account>>,
    bootstrap: crate::ScratchGrant<'_>,
) -> Result<Projection, ProjectionError> {
    let bytes = producer::caller_bytes::<S, _, _, _>(producer::produce::<S>)
        .map_err(crate::traversal::root_scope::record_fault)?;
    let frame = context
        .reserve(1, bytes)
        .map_err(|source| crate::traversal::root_scope::record_fault(source.into()));
    if crate::projection_checkpoint()?.is_break() {
        return Ok(Projection::Stopped);
    }
    let frame = frame?;
    drop(bootstrap);
    if crate::projection_checkpoint()?.is_break() {
        return Ok(Projection::Stopped);
    }
    crate::with_typed_failure_scope(move |capture| {
        let selected = std::cell::Cell::new(None);
        let delivery_bytes =
            producer::delivery_bytes().map_err(crate::traversal::root_scope::record_fault)?;
        // The caller owns the staged state, and the root protocol owns its
        // producer and delivery slots. Neither needs a second preparation frame.
        let outcome = try_root_protocol_from_state_in(
            context,
            (source, visitor, capture, &selected),
            producer::produce::<S>,
            delivery_bytes,
        )
        .map_err(|located| located.cause);
        let outcome = match selected.take() {
            Some(source) => Err(source),
            None => outcome.map(|projected| match projected {
                Ok(projected) => projected,
                Err(never) => match never {},
            }),
        };
        drop(return_reservation);
        drop(frame);
        match outcome {
            Err(source) => Err(source),
            Ok(projected) => match crate::projection_checkpoint()? {
                ControlFlow::Continue(()) => Ok(projected),
                ControlFlow::Break(()) => Ok(Projection::Stopped),
            },
        }
    })
    .map_err(|error| match error {
        crate::TypedFailureBoundaryError::Operation(source) => source,
        crate::TypedFailureBoundaryError::Unreported => ProjectionError::UnreportedTypedFailure,
    })
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;
    use crate::{ReleaseToken, ScratchAccount, ScratchRefusal, SourceNode, SourceVisitor};

    #[derive(Debug)]
    struct LateStage<'call>(&'call Cell<bool>);

    impl SourceValue for LateStage<'_> {
        fn visit_source_root(&self, _: &mut SourceVisitor<'_>) -> ControlFlow<()> {
            panic!("staged source used direct root")
        }

        fn visit_staged_source_root(
            &self,
            visitor: &mut SourceVisitor<'_>,
        ) -> Result<ControlFlow<()>, ProjectionError> {
            let _ = visitor(SourceNode::Null);
            self.0.set(true);
            Err(crate::SourceStagingError::UnavailableRoot.into())
        }
    }

    #[derive(Debug, bon::Builder)]
    #[builder(start_fn(vis = ""), builder_type(vis = ""))]
    struct LaterReleaseFault {
        armed: Cell<bool>,
        #[builder(default)]
        local: Cell<bool>,
        #[builder(default)]
        attempted: Cell<bool>,
        #[builder(default)]
        saw_stop: Cell<bool>,
    }

    impl ScratchAccount for LaterReleaseFault {
        fn local_source_checkpoint(&self) -> Option<ControlFlow<()>> {
            self.local.get().then_some(ControlFlow::Continue(()))
        }

        fn reserve(&self, _: u64, _: u64) -> Result<crate::SourceScratchReceipt, ScratchRefusal> {
            Ok(crate::SourceScratchReceipt::raw())
        }

        fn release(&self, _: ReleaseToken, _: u64, _: u64) {
            if self.armed.replace(false) {
                self.attempted.set(true);
                self.saw_stop
                    .set(crate::traversal::typed_failure_scope::pending_typed_failure());
                crate::traversal::root_scope::record_fault(ProjectionError::ZeroRoot);
            }
        }

        fn admit_entries(&self, _: u64) -> Result<(), ScratchRefusal> {
            Ok(())
        }
    }

    #[test]
    fn staged_return_bootstrap_refusal_keeps_the_original_sibling() {
        let support_bytes = caller_support_bytes().unwrap();
        let bootstrap_bytes = bootstrap_bytes().unwrap();
        for admitted in [bootstrap_bytes - 1, bootstrap_bytes] {
            let account = crate::source::test_support::LimitedScratchAccount::new(
                1 + support_bytes + admitted,
            );
            let context = SourceContext::charged(&account);
            let sibling = context.reserve(1, 1).unwrap();
            let support = context.reserve(1, support_bytes).unwrap();
            let visited = Cell::new(false);
            let result = stage_source_in(&context, &LateStage(&visited), &mut |_| {
                panic!("an unadmitted staged source must not reach its consumer")
            });
            assert!(matches!(result, Err(ProjectionError::Scratch(_))));
            assert!(!visited.get());
            let retained_at_refusal = account.refusal().unwrap().0;
            if admitted == bootstrap_bytes {
                assert_eq!(retained_at_refusal, 1 + support_bytes + bootstrap_bytes);
            } else {
                assert_eq!(retained_at_refusal, 1 + support_bytes);
            }
            assert_eq!(account.retained(), 1 + support_bytes);
            drop(support);
            assert_eq!(account.retained(), 1);
            drop(sibling);
            assert_eq!(account.retained(), 0);
        }
    }

    #[test]
    fn staged_provider_error_precedes_the_later_release_fault() {
        for local in [false, true] {
            let account = LaterReleaseFault::builder()
                .armed(Cell::new(false))
                .local(Cell::new(local))
                .build();
            let context = SourceContext::charged(&account);
            let visits = Cell::new(0);
            let support = context.reserve(1, caller_support_bytes().unwrap()).unwrap();
            let outcome = stage_source_in(&context, &LateStage(&account.armed), &mut |_| {
                visits.set(visits.get() + 1);
                ControlFlow::Continue(())
            });
            assert!(matches!(
                outcome,
                Err(ProjectionError::Staging(
                    crate::SourceStagingError::UnavailableRoot
                ))
            ));
            assert_eq!(visits.get(), 1);
            assert!(account.attempted.get());
            assert!(account.saw_stop.get());
            drop(support);
        }
    }

    #[test]
    fn staged_source_reports_a_missing_local_checkpoint_before_delivery() {
        #[derive(Debug)]
        struct RemovesCheckpoint<'scope>(&'scope Cell<bool>);

        impl SourceValue for RemovesCheckpoint<'_> {
            fn visit_source_root(&self, _: &mut SourceVisitor<'_>) -> ControlFlow<()> {
                panic!("staged source used direct root")
            }

            fn visit_staged_source_root(
                &self,
                visitor: &mut SourceVisitor<'_>,
            ) -> Result<ControlFlow<()>, ProjectionError> {
                self.0.set(false);
                Ok(visitor(SourceNode::Null))
            }
        }

        let account = LaterReleaseFault::builder()
            .armed(Cell::new(false))
            .local(Cell::new(true))
            .build();
        let context = SourceContext::charged(&account);
        let outcome = stage_source_in(&context, &RemovesCheckpoint(&account.local), &mut |_| {
            panic!("consumer reached without the original local progress authority")
        });
        assert!(matches!(
            outcome,
            Err(ProjectionError::MissingScratchCheckpoint)
        ));
    }

    #[test]
    fn earlier_typed_stop_precedes_the_later_staged_provider_error() {
        let outcome = crate::with_typed_failure_scope(|capture| {
            let account = crate::source::test_support::LimitedScratchAccount::new(u64::MAX);
            let context = SourceContext::charged(&account);
            let returned = Cell::new(false);
            let support = context.reserve(1, caller_support_bytes().unwrap()).unwrap();
            let result = stage_source_in(&context, &LateStage(&returned), &mut |_| {
                assert_eq!(capture.capture(), Ok(true));
                ControlFlow::Continue(())
            });
            assert!(returned.get());
            assert!(matches!(result, Ok(Projection::Stopped)));
            drop(support);
            assert_eq!(account.retained(), 0);
            Err::<(), _>(std::io::Error::from(std::io::ErrorKind::Interrupted))
        });
        assert!(
            matches!(outcome, Err(crate::TypedFailureBoundaryError::Operation(source)) if source.kind() == std::io::ErrorKind::Interrupted)
        );
    }
}
