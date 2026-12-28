use std::ops::ControlFlow;

use super::ProjectionError;
use super::root_scope::{Located, RootFault, RootScope, has_pending_fault, pending_fault};
use super::typed_failure_scope::pending_typed_failure;

/// Checks the enclosing traversal before model work or resource admission.
///
/// A pending typed failure stops work without replacing its original cause.
///
/// # Errors
/// Original pending producer-protocol failure.
pub fn projection_checkpoint() -> Result<ControlFlow<()>, ProjectionError> {
    ProjectionError::checkpoint()
}

/// Carries a tentative admission through a projection checkpoint.
///
/// A stop releases the tentative value. The original root fault stays
/// live through that release and still takes precedence.
///
/// # Errors
/// Original pending producer-protocol failure.
#[doc(hidden)]
pub fn projection_checkpoint_after<T>(tentative: T) -> Result<ControlFlow<(), T>, ProjectionError> {
    if has_pending_fault() {
        let _scope = RootScope::enter();
        drop(tentative);
        return Err(pending_fault().unwrap_or(ProjectionError::UnreportedTypedFailure));
    }
    if pending_typed_failure() {
        return Ok(ControlFlow::Break(()));
    }
    Ok(ControlFlow::Continue(tentative))
}

/// Checks pending producer and caller state while retaining the original occurrence.
pub(crate) fn projection_checkpoint_located() -> Result<ControlFlow<()>, Located> {
    Located::checkpoint()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{NodeVisitor, WireNode, WireValue, project, try_project};

    #[test]
    fn checkpoint_releases_the_tentative_owner_before_returning_the_first_fault() {
        use super::super::root_scope::record_fault;
        use std::cell::Cell;

        struct Tentative<'a> {
            _owner: RootScope,
            released: &'a Cell<bool>,
        }

        impl Drop for Tentative<'_> {
            fn drop(&mut self) {
                let fault = record_fault(ProjectionError::ProducerStopped);
                self.released.set(fault == ProjectionError::ZeroRoot);
            }
        }

        let released = Cell::new(false);
        let owner = RootScope::enter();
        record_fault(ProjectionError::ZeroRoot);
        let tentative = Tentative {
            _owner: owner,
            released: &released,
        };
        assert!(matches!(
            projection_checkpoint_after(tentative),
            Err(ProjectionError::ZeroRoot),
        ));
        assert!(released.get());
        assert_eq!(projection_checkpoint(), Ok(ControlFlow::Continue(())));
    }

    #[derive(Debug)]
    struct AfterTyped;

    impl WireValue for AfterTyped {
        fn visit_root(&self, visitor: &mut NodeVisitor<'_>) -> ControlFlow<()> {
            assert!(visitor(WireNode::Null).is_break());
            assert_eq!(projection_checkpoint(), Ok(ControlFlow::Break(())));
            ControlFlow::Break(())
        }
    }

    #[test]
    fn typed_stop_checkpoint_keeps_the_original_failure_and_clears_on_return() {
        assert_eq!(projection_checkpoint(), Ok(ControlFlow::Continue(())));
        let failure = try_project(&AfterTyped, &mut |_| {
            Err::<ControlFlow<()>, _>(std::io::Error::from(std::io::ErrorKind::Interrupted))
        });
        assert!(matches!(
            failure,
            Err(crate::ProjectionVisitError::Visitor { source })
                if source.kind() == std::io::ErrorKind::Interrupted
        ));
        assert_eq!(projection_checkpoint(), Ok(ControlFlow::Continue(())));
    }

    #[derive(Debug)]
    struct Empty;

    impl WireValue for Empty {
        fn visit_root(&self, _: &mut NodeVisitor<'_>) -> ControlFlow<()> {
            ControlFlow::Continue(())
        }
    }

    impl crate::SourceValue for Empty {
        fn visit_source_root(&self, _: &mut crate::SourceVisitor<'_>) -> ControlFlow<()> {
            panic!("pending protocol fault must prevent provider access")
        }
    }

    #[derive(Debug)]
    struct AfterProtocol;

    impl WireValue for AfterProtocol {
        fn visit_root(&self, visitor: &mut NodeVisitor<'_>) -> ControlFlow<()> {
            assert!(visitor(WireNode::Null).is_break());
            assert_eq!(projection_checkpoint(), Err(ProjectionError::ZeroRoot));
            ControlFlow::Break(())
        }
    }

    #[test]
    fn protocol_checkpoint_keeps_the_first_fault_and_clears_on_return() {
        assert_eq!(
            project(&AfterProtocol, &mut |_| {
                assert_eq!(
                    project(&Empty, &mut |_| ControlFlow::Continue(())),
                    Err(ProjectionError::ZeroRoot)
                );
                ControlFlow::Continue(())
            }),
            Err(ProjectionError::ZeroRoot)
        );
        assert_eq!(projection_checkpoint(), Ok(ControlFlow::Continue(())));
    }

    #[test]
    fn checked_model_prework_preserves_the_pending_occurrence() {
        use crate::traversal::root_scope::{RootScope, record_fault, with_occurrence};
        use crate::{ModelProjectionError, ModelVisitError, SourceContext};
        use std::convert::Infallible;

        let scope = RootScope::enter();
        with_occurrence(7, || record_fault(ProjectionError::ZeroRoot));
        let context = SourceContext::refusing();
        let result = crate::prepare_direct_model_visit::<u8, Infallible>(&context);
        assert!(
            matches!(
                result,
                Err(ModelVisitError::Model(ModelProjectionError::Occurrence {
                    index: 7,
                    source: ProjectionError::ZeroRoot,
                }))
            ),
            "original occurrence was erased: {result:?}"
        );
        assert!(matches!(
            crate::model_projection_checkpoint::<Infallible>(),
            Err(ModelProjectionError::Occurrence {
                index: 7,
                source: ProjectionError::ZeroRoot
            })
        ));
        let routed =
            crate::project_model_value::<u8, _>(&SourceContext::refusing(), &Empty, &mut |_| {
                panic!("pending protocol fault must prevent routed model work")
            });
        assert!(
            matches!(
                routed,
                Err(ModelProjectionError::Occurrence {
                    index: 7,
                    source: ProjectionError::ZeroRoot,
                })
            ),
            "routed occurrence was erased: {routed:?}"
        );
        let constructed = crate::construct_model_value::<u8, _>(&SourceContext::refusing(), &Empty);
        assert!(
            matches!(
                constructed,
                Err(ModelProjectionError::Occurrence {
                    index: 7,
                    source: ProjectionError::ZeroRoot,
                })
            ),
            "construction occurrence was erased: {constructed:?}"
        );
        drop(scope);
        assert_eq!(projection_checkpoint(), Ok(ControlFlow::Continue(())));
    }
}
