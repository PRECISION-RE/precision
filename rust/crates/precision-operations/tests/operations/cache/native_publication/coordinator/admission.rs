use super::super::super::support::changed_build_parts;
use super::{open, selected_native};
use crate::support::Workspace;
use precision_operations::{NativeProducerError, OperationError};
use precision_pass_host::PassBudget;
use precision_resource_bounds::{ResourceBound, ResourceBounds};
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

fn exhaust(budget: &mut PassBudget<'_>, whole_limit: usize) -> Result<(), OperationError> {
    budget
        .charge_payload(whole_limit)
        .map_err(NativeProducerError::from)?;
    budget
        .charge_payload(1)
        .map_err(NativeProducerError::from)?;
    Ok(())
}

#[test]
fn initialization_and_item_admission_refuse_before_invocation_or_publication() {
    for initial in [false, true] {
        let workspace = Workspace::new();
        let (operations, _, _) = selected_native(&workspace);
        drop(operations);
        let calls = Arc::new(AtomicUsize::new(0));
        let bounds = ResourceBounds::default();
        let whole_limit = usize::try_from(bounds.limit(ResourceBound::PassMemory)).unwrap();
        let operations = open(&workspace, changed_build_parts(&calls), bounds);
        let before = crate::support::complete_status(&operations).unwrap();
        let outcome = operations
            .recompute_selected_with(
                |budget| {
                    if initial {
                        exhaust(budget, whole_limit)
                    } else {
                        Ok(())
                    }
                },
                |_, _, _, _, budget| {
                    if initial {
                        Ok(())
                    } else {
                        exhaust(budget, whole_limit)
                    }
                },
                |_, _, _| -> Result<std::ops::ControlFlow<()>, OperationError> {
                    panic!("an unadmitted response must not execute its projection")
                },
                |batch, budget, _owner| {
                    let failure = batch.outcomes.unwrap_err();
                    assert_eq!(failure.completed.len(), 0);
                    assert_eq!(batch.projections, []);
                    assert!(budget.check_payload(whole_limit).is_err());
                    assert!(matches!(
                        super::refusal_assertions::cause::<
                            precision_resource_bounds::ResourceBoundError,
                        >(&failure.cause),
                        precision_resource_bounds::ResourceBoundError::LimitReached {
                            bound: ResourceBound::PassMemory,
                            ..
                        }
                    ));
                },
            )
            .unwrap();
        assert!(outcome.is_continue());
        let after = crate::support::complete_status(&operations).unwrap();
        assert_eq!(calls.load(Ordering::SeqCst), 0);
        assert_eq!(after.revision, before.revision);
        assert_eq!(after.selected, before.selected);
        assert_eq!(after.catalog, before.catalog);
        assert_eq!(after.invocations.len(), 0);
        assert_eq!(
            operations
                .recompute_selected()
                .unwrap()
                .continue_value()
                .expect("recompute completed")
                .len(),
            1
        );
    }
}
