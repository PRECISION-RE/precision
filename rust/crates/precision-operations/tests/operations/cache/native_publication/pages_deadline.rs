use std::sync::{Arc, atomic::AtomicUsize};
use std::time::Duration;

use precision_clock::SteppingClock;
use precision_journal::EvidenceKind;
use precision_operations::OperationError;
use precision_pass_host::PassStop;
use precision_resource_bounds::ResourceBounds;

use super::super::support::{counting_parts, open, open_with_clock};
use crate::support::{Workspace, human};

const REQUEST_MEMORY_LIMIT: u64 = 1_048_576;
const ROOT_RESIDENCY_CEILING: u64 = 16 * 1024;

fn initial_request_residency(operations: &Arc<crate::support::TestOperations>) -> u64 {
    let scope = operations
        .request_scope()
        .unwrap()
        .continue_value()
        .expect("request scope completed");
    let failure = precision_pass_host::PassBudget::new(scope.context())
        .charge_payload(usize::try_from(REQUEST_MEMORY_LIMIT).unwrap())
        .unwrap_err();
    let PassStop::Bound(precision_resource_bounds::ResourceBoundError::LimitReached {
        bound: precision_resource_bounds::ResourceBound::PassMemory,
        limit: REQUEST_MEMORY_LIMIT,
        attempted,
    }) = failure
    else {
        panic!("expected the original memory refusal")
    };
    let initial = attempted.checked_sub(REQUEST_MEMORY_LIMIT).unwrap();
    assert!(initial > size_of_val(&scope) as u64);
    assert!(initial <= ROOT_RESIDENCY_CEILING);
    initial
}

fn shared_owner_bytes<T>(_: &T) -> u64 {
    u64::try_from(precision_resource_bounds::arc_allocation_requested_bytes::<T>().unwrap())
        .unwrap()
}

#[test]
fn sharing_a_request_admits_both_frames_before_releasing_the_original() {
    let workspace = Workspace::new();
    let bounds = ResourceBounds::builder()
        .pass_memory_bytes(REQUEST_MEMORY_LIMIT)
        .build();
    let operations = Arc::new(open(
        &workspace,
        counting_parts(&Arc::new(AtomicUsize::new(0))),
        bounds,
    ));
    let initial = initial_request_residency(&operations);
    let scope = operations
        .request_scope()
        .unwrap()
        .continue_value()
        .expect("request scope completed");
    let frame = u64::try_from(size_of_val(&scope)).unwrap();
    let shared = shared_owner_bytes(&scope);
    let sibling = REQUEST_MEMORY_LIMIT - initial - shared;
    precision_pass_host::PassBudget::new(scope.context())
        .charge_payload(usize::try_from(sibling + 1).unwrap())
        .unwrap();
    let refused = scope.share();
    assert!(
        matches!(
            refused,
            Err(OperationError::Bound(
                precision_resource_bounds::ResourceBoundError::LimitReached {
                    bound: precision_resource_bounds::ResourceBound::PassMemory,
                    limit: REQUEST_MEMORY_LIMIT,
                    attempted,
                }
            )) if attempted == REQUEST_MEMORY_LIMIT + 1
        ),
        "unexpected shared scope outcome: {refused:?}"
    );

    let scope = operations
        .request_scope()
        .unwrap()
        .continue_value()
        .expect("request scope completed");
    precision_pass_host::PassBudget::new(scope.context())
        .charge_payload(usize::try_from(sibling).unwrap())
        .unwrap();
    let shared = scope
        .share()
        .unwrap()
        .continue_value()
        .expect("sharing completed");
    assert!(std::ptr::eq(shared.operations(), operations.as_ref()));
    let clone = Arc::clone(&shared);
    drop(shared);
    assert!(clone.context().check_memory_overlap(frame).is_ok());
    assert!(matches!(
        clone.context().check_memory_overlap(frame + 1),
        Err(precision_resource_bounds::ResourceRunError::Resource(
            precision_resource_bounds::ResourceBoundError::LimitReached {
                bound: precision_resource_bounds::ResourceBound::PassMemory,
                limit: REQUEST_MEMORY_LIMIT,
                attempted,
            }
        )) if attempted == REQUEST_MEMORY_LIMIT + 1
    ));
}

#[test]
fn sharing_preserves_a_prior_typed_stop() {
    let workspace = Workspace::new();
    let operations = Arc::new(open(
        &workspace,
        counting_parts(&Arc::new(AtomicUsize::new(0))),
        ResourceBounds::default(),
    ));
    let scope = operations
        .request_scope()
        .unwrap()
        .continue_value()
        .expect("request scope completed");
    let result = precision_wire_model::with_typed_failure_scope(|capture| {
        assert_eq!(capture.capture(), Ok(true));
        assert!(scope.share().unwrap().is_break());
        Err::<(), _>(std::io::Error::from(std::io::ErrorKind::Interrupted))
    });
    assert!(
        matches!(result, Err(precision_wire_model::TypedFailureBoundaryError::Operation(source)) if source.kind() == std::io::ErrorKind::Interrupted)
    );
}

#[test]
fn metadata_projection_uses_the_request_authority_with_its_existing_charge() {
    fn assert_send_sync<T: Send + Sync>(_: &T) {}
    let workspace = Workspace::new();
    let bounds = ResourceBounds::builder()
        .pass_memory_bytes(1_048_576)
        .build();
    let operations = Arc::new(open(
        &workspace,
        counting_parts(&Arc::new(AtomicUsize::new(0))),
        bounds,
    ));
    let initial = initial_request_residency(&operations);
    let scope = operations
        .request_scope()
        .unwrap()
        .continue_value()
        .expect("request scope completed");
    assert_send_sync(&scope);
    assert!(std::ptr::eq(scope.operations(), operations.as_ref()));
    precision_pass_host::PassBudget::new(scope.context())
        .charge_payload(usize::try_from(REQUEST_MEMORY_LIMIT - initial).unwrap())
        .unwrap();
    let request = precision_journal::NamespaceMetadataPageRequest::builder()
        .source(precision_journal::NamespaceSource::Observed)
        .limit(1)
        .build();
    let called = std::cell::Cell::new(false);
    let outcome = scope.namespace_metadata_page_with(&request, |_, _, _| {
        called.set(true);
        Ok::<_, OperationError>(std::ops::ControlFlow::Continue(()))
    });
    let failure = outcome.unwrap_err();
    let mut cause: Option<&dyn std::error::Error> = Some(&failure);
    assert!(
        std::iter::from_fn(|| {
            let current = cause?;
            cause = current.source();
            Some(current)
        })
        .any(|cause| matches!(
            cause.downcast_ref::<precision_resource_bounds::ResourceBoundError>(),
            Some(precision_resource_bounds::ResourceBoundError::LimitReached {
                bound: precision_resource_bounds::ResourceBound::PassMemory,
                limit: 1_048_576,
                attempted,
            }) if *attempted > 1_048_576
        ))
    );
    assert!(!called.get());
    let healthy = operations
        .request_scope()
        .unwrap()
        .continue_value()
        .expect("request scope completed");
    let outcome = healthy
        .namespace_metadata_page_with(&request, |_, _, _| {
            Ok::<_, OperationError>(std::ops::ControlFlow::Continue(()))
        })
        .unwrap();
    assert!(matches!(outcome, std::ops::ControlFlow::Continue(Ok(()))));
}

#[test]
fn an_earlier_typed_stop_precedes_request_scope_construction() {
    let workspace = Workspace::new();
    let operations = Arc::new(open(
        &workspace,
        counting_parts(&Arc::new(AtomicUsize::new(0))),
        ResourceBounds::default(),
    ));
    let result = precision_wire_model::with_typed_failure_scope(|capture| {
        assert_eq!(capture.capture(), Ok(true));
        assert!(operations.request_scope().unwrap().is_break());
        Err::<(), _>(std::io::Error::from(std::io::ErrorKind::Interrupted))
    });
    assert!(
        matches!(result, Err(precision_wire_model::TypedFailureBoundaryError::Operation(source)) if source.kind() == std::io::ErrorKind::Interrupted)
    );
    assert!(operations.request_scope().unwrap().is_continue());
}

#[test]
fn a_stopped_scope_does_not_enter_metadata_projection() {
    let workspace = Workspace::new();
    let operations = Arc::new(open(
        &workspace,
        counting_parts(&Arc::new(AtomicUsize::new(0))),
        ResourceBounds::default(),
    ));
    let scope = operations
        .request_scope()
        .unwrap()
        .continue_value()
        .expect("request scope completed");
    let request = precision_journal::NamespaceMetadataPageRequest::builder()
        .source(precision_journal::NamespaceSource::Observed)
        .limit(1)
        .build();
    let called = std::cell::Cell::new(false);
    let result = precision_wire_model::with_typed_failure_scope(|capture| {
        assert_eq!(capture.capture(), Ok(true));
        let outcome = scope
            .namespace_metadata_page_with(&request, |_, _, _| {
                called.set(true);
                Ok::<_, OperationError>(std::ops::ControlFlow::Continue(()))
            })
            .unwrap();
        assert!(outcome.is_break());
        Err::<(), _>(std::io::Error::from(std::io::ErrorKind::Interrupted))
    });
    assert!(
        matches!(result, Err(precision_wire_model::TypedFailureBoundaryError::Operation(source)) if source.kind() == std::io::ErrorKind::Interrupted)
    );
    assert!(!called.get());
}

#[test]
fn a_stopped_scope_does_not_initialize_selected_recompute() {
    let workspace = Workspace::new();
    let operations = Arc::new(open(
        &workspace,
        counting_parts(&Arc::new(AtomicUsize::new(0))),
        ResourceBounds::default(),
    ));
    let scope = operations
        .request_scope()
        .unwrap()
        .continue_value()
        .expect("request scope completed");
    let called = std::cell::Cell::new(false);
    let result = precision_wire_model::with_typed_failure_scope(|capture| {
        assert_eq!(capture.capture(), Ok(true));
        let outcome = scope
            .recompute_selected_with(
                |_| {
                    called.set(true);
                    Ok(())
                },
                |_, _, _, _, _| Ok(()),
                |_, _, _| Ok(std::ops::ControlFlow::Continue(())),
                |_, _, _| (),
            )
            .unwrap();
        assert!(outcome.is_break());
        Err::<(), _>(std::io::Error::from(std::io::ErrorKind::Interrupted))
    });
    assert!(
        matches!(result, Err(precision_wire_model::TypedFailureBoundaryError::Operation(source)) if source.kind() == std::io::ErrorKind::Interrupted)
    );
    assert!(!called.get());
}

#[test]
fn selected_recompute_uses_the_same_request_memory_account() {
    let workspace = Workspace::new();
    let bounds = ResourceBounds::builder()
        .pass_memory_bytes(1_048_576)
        .build();
    let operations = Arc::new(open(
        &workspace,
        counting_parts(&Arc::new(AtomicUsize::new(0))),
        bounds,
    ));
    let initial = initial_request_residency(&operations);
    let scope = operations
        .request_scope()
        .unwrap()
        .continue_value()
        .expect("request scope completed");
    precision_pass_host::PassBudget::new(scope.context())
        .charge_payload(usize::try_from(REQUEST_MEMORY_LIMIT - initial).unwrap())
        .unwrap();
    let result = scope
        .recompute_selected_with(
            |budget| {
                budget
                    .charge_payload(1)
                    .map_err(precision_operations::NativeProducerError::from)
                    .map_err(OperationError::from)
            },
            |_, _, _, _, _| Ok(()),
            |_, _, _| Ok(std::ops::ControlFlow::Continue(())),
            |batch, _, _| batch.outcomes,
        )
        .unwrap()
        .continue_value()
        .expect("recompute completed");
    let failure = result.unwrap_err();
    let mut cause: Option<&dyn std::error::Error> = Some(&failure);
    assert!(
        std::iter::from_fn(|| {
            let current = cause?;
            cause = current.source();
            Some(current)
        })
        .any(|cause| matches!(
            cause.downcast_ref::<precision_resource_bounds::ResourceBoundError>(),
            Some(
                precision_resource_bounds::ResourceBoundError::LimitReached {
                    bound: precision_resource_bounds::ResourceBound::PassMemory,
                    limit: 1_048_576,
                    attempted: 1_048_577,
                }
            )
        ))
    );
    let healthy = operations
        .request_scope()
        .unwrap()
        .continue_value()
        .expect("request scope completed");
    let outcome = healthy
        .recompute_selected_with(
            |_| Ok(()),
            |_, _, _, _, _| Ok(()),
            |_, _, _| Ok(std::ops::ControlFlow::Continue(())),
            |batch, _, _| batch.outcomes,
        )
        .unwrap()
        .continue_value()
        .expect("recompute completed")
        .unwrap();
    assert!(outcome.is_empty());
}

#[test]
fn metadata_consumer_failure_precedes_later_deadline_and_success_still_checks_it() {
    let workspace = Workspace::new();
    let clock = Arc::new(precision_clock::ManualClock::new());
    let bounds = ResourceBounds::builder().pass_time_budget_ms(100).build();
    let operations = open_with_clock(
        &workspace,
        counting_parts(&Arc::new(AtomicUsize::new(0))),
        bounds,
        clock.clone() as Arc<dyn precision_clock::Clock>,
    );
    let request = precision_journal::NamespaceMetadataPageRequest::builder()
        .source(precision_journal::NamespaceSource::Observed)
        .limit(1)
        .build();
    let failed = operations
        .namespace_metadata_page_with(&request, |_, _, _| {
            clock.advance(Duration::from_millis(100));
            Err::<std::ops::ControlFlow<()>, _>("first consumer cause")
        })
        .unwrap();
    assert_eq!(
        failed,
        std::ops::ControlFlow::Continue(Err("first consumer cause"))
    );
    let completed = operations.namespace_metadata_page_with(&request, |_, _, _| {
        clock.advance(Duration::from_millis(100));
        Ok::<_, &'static str>(std::ops::ControlFlow::Continue(()))
    });
    assert!(completed.is_err());
    let mut cause: Option<&dyn std::error::Error> = Some(completed.as_ref().unwrap_err());
    assert!(
        std::iter::from_fn(|| {
            let current = cause?;
            cause = current.source();
            Some(current)
        })
        .any(|cause| matches!(
            cause.downcast_ref::<PassStop>(),
            Some(PassStop::DeadlineReached)
        ))
    );
}

#[test]
fn metadata_consumer_stop_does_not_run_success_validation() {
    let workspace = Workspace::new();
    let clock = Arc::new(precision_clock::ManualClock::new());
    let bounds = ResourceBounds::builder().pass_time_budget_ms(100).build();
    let operations = Arc::new(open_with_clock(
        &workspace,
        counting_parts(&Arc::new(AtomicUsize::new(0))),
        bounds,
        clock.clone() as Arc<dyn precision_clock::Clock>,
    ));
    let scope = operations
        .request_scope()
        .unwrap()
        .continue_value()
        .expect("request scope completed");
    let request = precision_journal::NamespaceMetadataPageRequest::builder()
        .source(precision_journal::NamespaceSource::Observed)
        .limit(1)
        .build();
    let outcome = scope
        .namespace_metadata_page_with(&request, |_, _, _| {
            clock.advance(Duration::from_millis(100));
            Ok::<_, &'static str>(std::ops::ControlFlow::<(), ()>::Break(()))
        })
        .unwrap();
    assert!(outcome.is_break());
}

#[test]
fn payload_reads_inherit_the_operations_deadline_before_entering_the_projection() {
    let workspace = Workspace::new();
    let namespace = {
        let operations = open(
            &workspace,
            counting_parts(&Arc::new(AtomicUsize::new(0))),
            ResourceBounds::default(),
        );
        let path = workspace.root().join("payload-deadline.exe");
        std::fs::write(&path, precision_fixtures::import_thunk_image()).unwrap();
        let input = operations
            .load_input(&path, &human("page-deadline", "alice"))
            .unwrap()
            .continue_value()
            .expect("input loading must complete")
            .image()
            .identity();
        let produced = operations
            .produce_native(input, &[], 4)
            .unwrap()
            .continue_value()
            .expect("native production must complete");
        operations.end_session().unwrap();
        produced.namespace
    };
    for budget in [32, 60_000] {
        let operations = open_with_clock(
            &workspace,
            counting_parts(&Arc::new(AtomicUsize::new(0))),
            ResourceBounds::builder()
                .pass_time_budget_ms(budget)
                .build(),
            Arc::new(SteppingClock::new(Duration::from_millis(1))),
        );
        let before = operations
            .project()
            .journal()
            .analysis_summary()
            .unwrap()
            .continue_value()
            .expect("analysis summary must complete")
            .revision;
        let mut projected = false;
        let result = operations.namespace_claims_page_with(namespace, None, None, 16, |page, _| {
            projected = true;
            assert_ne!(page.items.len(), 0);
            Ok(std::ops::ControlFlow::Continue(()))
        });
        check_result(result, projected, budget);
        for kind in [
            EvidenceKind::Read,
            EvidenceKind::Reference,
            EvidenceKind::ReturnRead,
            EvidenceKind::ReturnQuery,
            EvidenceKind::Refusal,
        ] {
            let mut projected = false;
            let result =
                operations.namespace_rows_page_with(namespace, kind, None, None, 16, |_, _| {
                    projected = true;
                    Ok(std::ops::ControlFlow::Continue(()))
                });
            check_result(result, projected, budget);
        }
        assert_eq!(
            operations
                .project()
                .journal()
                .analysis_summary()
                .unwrap()
                .continue_value()
                .expect("analysis summary must complete")
                .revision,
            before
        );
    }
}

fn check_result(
    result: Result<std::ops::ControlFlow<()>, OperationError>,
    projected: bool,
    budget: u64,
) {
    if budget == 60_000 {
        assert!(result.unwrap().is_continue());
        assert!(projected);
    } else {
        let failure = result.unwrap_err();
        assert!(!projected, "the source read must stop before projection");
        let mut source: Option<&dyn std::error::Error> = Some(&failure);
        let mut original_deadline = false;
        while let Some(cause) = source {
            if matches!(
                cause.downcast_ref::<PassStop>(),
                Some(PassStop::DeadlineReached)
            ) {
                original_deadline = true;
            }
            source = cause.source();
        }
        assert!(
            original_deadline,
            "the original operations deadline must survive: {failure:?}"
        );
    }
}
