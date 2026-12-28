use super::{changed_build_parts, open, selected_native};
use crate::support::{Workspace, human};
use precision_operations::OperationError;
use precision_resource_bounds::ResourceBounds;
use std::{
    cell::RefCell,
    sync::{Arc, atomic::AtomicUsize},
};

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "one scenario walked step by step, its order being what it checks"
)]
fn admission_and_projection_borrow_the_complete_original_success_refusal_prefix() {
    let workspace = Workspace::new();
    let (operations, input, _) = selected_native(&workspace);
    drop(operations);
    let operations = open(
        &workspace,
        changed_build_parts(&Arc::new(AtomicUsize::new(0))),
        ResourceBounds::default(),
    );
    for minimum in [5, 6] {
        let before = crate::support::complete_status(&operations).unwrap();
        operations
            .select_native_analysis(
                input,
                &[],
                minimum,
                before.revision,
                &human("progress-test", "alice"),
            )
            .unwrap()
            .continue_value()
            .expect("selection completed");
    }
    let before = crate::support::complete_status(&operations).unwrap();
    assert_eq!(before.selected.len(), 3);
    let admitted = RefCell::new(Vec::new());
    let projected = RefCell::new(Vec::new());
    let outcome = operations
        .recompute_selected_with(
            |_| Ok(()),
            |selection, _, failure, progress, _| {
                assert!(failure.is_none());
                assert_eq!(
                    progress.projections().len(),
                    progress
                        .completed()
                        .iter()
                        .filter(|held| held.outcome.is_ok())
                        .count()
                );
                admitted.borrow_mut().push((
                    selection.namespace,
                    progress
                        .completed()
                        .iter()
                        .map(|held| held.namespace)
                        .collect::<Vec<_>>(),
                ));
                Ok(())
            },
            |prepared, progress, _| {
                for (held, projection) in progress
                    .completed()
                    .iter()
                    .filter(|held| held.outcome.is_ok())
                    .zip(progress.projections())
                {
                    let original = held.outcome.as_ref().unwrap();
                    let projection: &(
                        precision_claims::NamespaceId,
                        precision_journal::AnalysisRevision,
                        usize,
                    ) = projection;
                    assert_eq!(original.namespace, projection.0);
                    assert_eq!(original.read_revision, projection.1);
                    assert_eq!(original.analysis.report().functions.len(), projection.2);
                }
                projected.borrow_mut().push((
                    prepared.namespace,
                    progress
                        .completed()
                        .iter()
                        .map(|held| held.namespace)
                        .collect::<Vec<_>>(),
                ));
                if progress.completed().len() == 1 {
                    return Err(OperationError::PolicyRequiresHuman);
                }
                Ok(std::ops::ControlFlow::Continue((
                    prepared.namespace,
                    prepared.read_revision,
                    prepared.report.functions.len(),
                )))
            },
            |batch, _, _| {
                let results = batch.outcomes.unwrap();
                assert_eq!(results.len(), 3);
                assert_eq!(batch.projections.len(), 2);
                assert!(results[0].outcome.is_ok());
                let failure = results[1].outcome.as_ref().unwrap_err();
                let OperationError::Pass(host) = failure.as_ref() else {
                    panic!("unexpected projection refusal: {failure:?}");
                };
                let precision_pass_host::PassFailureKind::Stopped(
                    precision_pass_host::PassStop::Failed(source),
                ) = host.kind()
                else {
                    panic!("unexpected projection host failure: {host:?}");
                };
                assert!(matches!(
                    source.downcast_ref::<OperationError>(),
                    Some(OperationError::PolicyRequiresHuman)
                ));
                assert!(results[2].outcome.is_ok());
                let namespaces = results
                    .iter()
                    .map(|held| held.namespace)
                    .collect::<Vec<_>>();
                for snapshots in [&*admitted.borrow(), &*projected.borrow()] {
                    assert_eq!(snapshots.len(), 3);
                    for (index, (current, prefix)) in snapshots.iter().enumerate() {
                        assert_eq!(*current, namespaces[index]);
                        assert_eq!(prefix.as_slice(), &namespaces[..index]);
                    }
                }
                for (result, projection) in results
                    .iter()
                    .filter_map(|held| held.outcome.as_ref().ok())
                    .zip(&batch.projections)
                {
                    assert_eq!(result.namespace, projection.0);
                    assert_eq!(result.read_revision, projection.1);
                    assert_eq!(result.analysis.report().functions.len(), projection.2);
                }
            },
        )
        .unwrap();
    assert!(outcome.is_continue());
    let after = crate::support::complete_status(&operations).unwrap();
    assert_eq!(after.selected, before.selected);
    assert_eq!(after.revision.canonical, before.revision.canonical);
}
