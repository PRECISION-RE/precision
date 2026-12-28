use std::ops::ControlFlow;

use crate::{DerivedError, JournalError};

/// Preserves the original protocol or typed stop before another effect.
pub(crate) fn projection_entry() -> Result<ControlFlow<()>, JournalError> {
    precision_wire_model::projection_checkpoint()
        .map_err(|source| DerivedError::from(source).into())
}

/// Checks the original caller only while no earlier projection stop is pending.
pub(crate) fn checked_checkpoint(
    checkpoint: &mut impl FnMut() -> Result<(), JournalError>,
) -> Result<ControlFlow<()>, JournalError> {
    if projection_entry()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let checked = checkpoint();
    if projection_entry()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    checked?;
    Ok(ControlFlow::Continue(()))
}

/// Propagate a refusal already observed by the caller of a nested inspection.
/// A reported stop keeps its owner. Success cannot explain the observed refusal.
pub(crate) fn refused_inspection<T, U>(
    result: Result<ControlFlow<(), T>, JournalError>,
) -> Result<ControlFlow<(), U>, JournalError> {
    match result? {
        ControlFlow::Break(()) => Ok(ControlFlow::Break(())),
        ControlFlow::Continue(_) => Err(DerivedError::UnreportedSourceInspection.into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use precision_resource_bounds::{ResourceBound, ResourceBoundError};

    #[test]
    fn a_refused_inspection_cannot_return_success_or_invent_a_stop() {
        let continued = refused_inspection::<_, ()>(Ok(ControlFlow::Continue(true)));
        assert!(matches!(
            continued,
            Err(JournalError::Derived(
                DerivedError::UnreportedSourceInspection
            ))
        ));
        assert!(matches!(
            refused_inspection::<(), ()>(Ok(ControlFlow::Break(()))),
            Ok(ControlFlow::Break(()))
        ));
        let original = JournalError::ResourceAdmission(ResourceBoundError::LimitReached {
            bound: ResourceBound::PassTimeBudget,
            limit: 7,
            attempted: 8,
        });
        assert!(matches!(
            refused_inspection::<(), ()>(Err(original)),
            Err(JournalError::ResourceAdmission(
                ResourceBoundError::LimitReached {
                    bound: ResourceBound::PassTimeBudget,
                    limit: 7,
                    attempted: 8
                }
            ))
        ));
    }

    #[test]
    fn preserves_the_original_checkpoint_refusal() {
        let stopped = checked_checkpoint(&mut || {
            Err(JournalError::ResourceAdmission(
                ResourceBoundError::LimitReached {
                    bound: ResourceBound::PassTimeBudget,
                    limit: 7,
                    attempted: 8,
                },
            ))
        });
        assert!(matches!(
            stopped,
            Err(JournalError::ResourceAdmission(
                ResourceBoundError::LimitReached {
                    bound: ResourceBound::PassTimeBudget,
                    limit: 7,
                    attempted: 8,
                }
            ))
        ));
    }

    #[test]
    fn prior_typed_stop_prevents_the_checkpoint() {
        let outcome = precision_wire_model::with_typed_failure_scope(|capture| {
            assert_eq!(capture.capture(), Ok(true));
            assert!(
                checked_checkpoint(&mut || panic!("checkpoint after stop"))
                    .unwrap()
                    .is_break()
            );
            Err::<(), _>(std::io::Error::from(std::io::ErrorKind::Interrupted))
        });
        assert!(
            matches!(outcome, Err(precision_wire_model::TypedFailureBoundaryError::Operation(source)) if source.kind() == std::io::ErrorKind::Interrupted)
        );
    }

    #[test]
    fn prior_protocol_failure_prevents_the_checkpoint() {
        use precision_wire_model::{NodeVisitor, ProjectionError, WireValue};
        use std::cell::RefCell;

        #[derive(Debug)]
        struct ZeroRoot;
        impl WireValue for ZeroRoot {
            fn visit_root(&self, _: &mut NodeVisitor<'_>) -> ControlFlow<()> {
                ControlFlow::Continue(())
            }
        }
        #[derive(Debug)]
        struct Nested<'a>(&'a RefCell<Option<JournalError>>);
        impl WireValue for Nested<'_> {
            fn visit_root(&self, _: &mut NodeVisitor<'_>) -> ControlFlow<()> {
                let _ =
                    precision_wire_model::project(&ZeroRoot, &mut |_| ControlFlow::Continue(()));
                *self.0.borrow_mut() =
                    checked_checkpoint(&mut || panic!("checkpoint after failure")).err();
                ControlFlow::Break(())
            }
        }
        let failure = RefCell::new(None);
        let _ =
            precision_wire_model::project(&Nested(&failure), &mut |_| ControlFlow::Continue(()));
        assert!(matches!(
            failure.into_inner(),
            Some(JournalError::Derived(DerivedError::Projection(
                ProjectionError::ZeroRoot
            )))
        ));
    }
}
