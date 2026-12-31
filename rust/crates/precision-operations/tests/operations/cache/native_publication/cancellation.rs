//! A call cancelled before its change changes nothing: asked for before it starts, or as its work ends.

#[cfg(windows)]
mod pending_entry;

use super::super::support::{changed_build_parts, counting_parts, open, published_witness};
use super::support::selected_native;
use crate::support::{Workspace, complete_status, human};
use precision_operations::OperationError;
use precision_pass_host::Cancellation;
use precision_resource_bounds::ResourceBounds;
use std::ops::ControlFlow;
use std::sync::{Arc, atomic::AtomicUsize};

#[test]
fn a_call_cancelled_before_it_starts_loads_stores_and_publishes_nothing() {
    let workspace = Workspace::new();
    let calls = Arc::new(AtomicUsize::new(0));
    let operations = open(
        &workspace,
        counting_parts(&calls),
        ResourceBounds::default(),
    );
    let (path, identity) = workspace.write_image("cancelled.exe");
    let who = human("native-test", "alice");
    let cancelled = Cancellation::new();
    cancelled.request();

    let loaded = cancelled.enter(|| operations.load_input(&path, &who));

    assert!(!matches!(loaded, Ok(ControlFlow::Continue(_))));
    assert!(cancelled.stopped());
    assert_eq!(operations.status().unwrap().inputs(), []);
    assert!(
        operations
            .load_input(&path, &who)
            .unwrap()
            .continue_value()
            .is_some()
    );

    let before = complete_status(&operations).unwrap();
    let cancelled = Cancellation::new();
    cancelled.request();
    let analysed = cancelled.enter(|| operations.analyze_static_cached(identity, &[], 4));
    let produced = cancelled.enter(|| operations.produce_native(identity, &[], 4));

    assert!(!matches!(analysed, Ok(ControlFlow::Continue(_))));
    assert!(!matches!(produced, Ok(ControlFlow::Continue(_))));
    let after = complete_status(&operations).unwrap();
    assert_eq!(after.revision, before.revision);
    assert_eq!(after.catalog, before.catalog);
    // Nothing was stored for it: the same analysis publishes its report now.
    let first = operations
        .analyze_static_cached(identity, &[], 4)
        .unwrap()
        .continue_value()
        .unwrap();
    published_witness(first.cache());
}

#[test]
fn a_cancellation_asked_for_as_the_work_ends_still_publishes_nothing() {
    let workspace = Workspace::new();
    let calls = Arc::new(AtomicUsize::new(0));
    let operations = open(
        &workspace,
        counting_parts(&calls),
        ResourceBounds::default(),
    );
    let (path, identity) = workspace.write_image("late.exe");
    operations
        .load_input(&path, &human("native-test", "alice"))
        .unwrap()
        .continue_value()
        .unwrap();
    let before = complete_status(&operations).unwrap();
    let call = Cancellation::new();

    let produced = call.enter(|| {
        operations.produce_native_with(identity, &[], 4, |_, _| {
            call.request();
            Ok::<_, OperationError>(ControlFlow::Continue(()))
        })
    });

    assert!(!matches!(produced, Ok(ControlFlow::Continue(_))));
    assert!(call.stopped());
    let after = complete_status(&operations).unwrap();
    assert_eq!(after.revision, before.revision);
    assert_eq!(after.catalog, before.catalog);
}

#[test]
fn a_cancelled_recompute_publishes_nothing_and_records_no_refusal() {
    for before_it_starts in [true, false] {
        let workspace = Workspace::new();
        let (operations, _, _) = selected_native(&workspace);
        drop(operations);
        let calls = Arc::new(AtomicUsize::new(0));
        let operations = open(
            &workspace,
            changed_build_parts(&calls),
            ResourceBounds::default(),
        );
        let before = complete_status(&operations).unwrap();
        let call = Cancellation::new();
        if before_it_starts {
            call.request();
        }

        let outcome = call.enter(|| {
            operations.recompute_selected_with(
                |_| Ok(()),
                |_, _, _, _, _| Ok(()),
                |_, _, _| {
                    call.request();
                    Ok::<_, OperationError>(ControlFlow::Continue(()))
                },
                |batch, _, _| batch.outcomes.is_ok(),
            )
        });

        // A request seen at a checkpoint fails the batch; one seen before the publication stops it.
        assert!(
            !matches!(outcome, Ok(ControlFlow::Continue(true))),
            "{before_it_starts}"
        );
        assert!(call.stopped(), "{before_it_starts}");
        let after = complete_status(&operations).unwrap();
        assert_eq!(after.revision, before.revision, "{before_it_starts}");
        assert_eq!(after.catalog, before.catalog, "{before_it_starts}");
        assert!(after.invocations.is_empty(), "{before_it_starts}");
    }
}
