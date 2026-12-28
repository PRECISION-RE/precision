//! Selection listing continuations bind to the digest of the whole selected set.

use super::super::support::{counting_parts, open};
use crate::support::{Workspace, human};
use precision_operations::OperationError;
use precision_resource_bounds::ResourceBounds;
use std::ops::ControlFlow;
use std::sync::{Arc, atomic::AtomicUsize};

#[test]
fn a_selection_continuation_is_stable_under_unrelated_derived_activity() {
    let workspace = Workspace::new();
    let operations = open(
        &workspace,
        counting_parts(&Arc::new(AtomicUsize::new(0))),
        ResourceBounds::default(),
    );
    let path = workspace.root().join("selection-pages.exe");
    std::fs::write(&path, precision_fixtures::import_thunk_image()).unwrap();
    let input = operations
        .load_input(&path, &human("native-test", "alice"))
        .unwrap()
        .continue_value()
        .expect("input loading must complete")
        .image()
        .identity();
    operations
        .produce_native(input, &[], 4)
        .unwrap()
        .continue_value()
        .expect("native production must complete");
    let alice = human("selection-test", "alice");
    let revision = operations
        .project()
        .journal()
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot must complete")
        .revision();
    operations
        .select_native_analysis(input, &[], 4, revision, &alice)
        .unwrap()
        .continue_value()
        .expect("native selection must complete");

    let (first_len, first_digest) = operations
        .selections_page_with(None, 10, None, |page, digest, _| {
            Ok::<_, OperationError>(ControlFlow::Continue((page.len(), digest)))
        })
        .unwrap()
        .continue_value()
        .expect("selection page must complete")
        .unwrap();
    assert_eq!(first_len, 1);

    let (again_len, again_digest) = operations
        .selections_page_with(None, 10, Some(first_digest), |page, digest, _| {
            Ok::<_, OperationError>(ControlFlow::Continue((page.len(), digest)))
        })
        .unwrap()
        .continue_value()
        .expect("selection page must complete")
        .unwrap();
    assert_eq!((again_len, again_digest), (1, first_digest));

    operations
        .produce_native(input, &[], 5)
        .unwrap()
        .continue_value()
        .expect("native production must complete");
    let (unrelated_len, unrelated_digest) = operations
        .selections_page_with(None, 10, Some(first_digest), |page, digest, _| {
            Ok::<_, OperationError>(ControlFlow::Continue((page.len(), digest)))
        })
        .unwrap()
        .continue_value()
        .expect("selection page must complete")
        .unwrap();
    assert_eq!((unrelated_len, unrelated_digest), (1, first_digest));
}

#[test]
fn a_changed_request_refuses_the_continuation_of_the_previous_set() {
    let workspace = Workspace::new();
    let operations = open(
        &workspace,
        counting_parts(&Arc::new(AtomicUsize::new(0))),
        ResourceBounds::default(),
    );
    let path = workspace.root().join("selection-request.exe");
    std::fs::write(&path, precision_fixtures::import_thunk_image()).unwrap();
    let input = operations
        .load_input(&path, &human("native-test", "alice"))
        .unwrap()
        .continue_value()
        .expect("input loading must complete")
        .image()
        .identity();
    operations
        .produce_native(input, &[], 4)
        .unwrap()
        .continue_value()
        .expect("native production must complete");
    operations
        .produce_native(input, &[], 5)
        .unwrap()
        .continue_value()
        .expect("native production must complete");
    let revision = operations
        .project()
        .journal()
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot must complete")
        .revision();
    operations
        .select_native_analysis(input, &[], 4, revision, &human("selection-test", "alice"))
        .unwrap()
        .continue_value()
        .expect("native selection must complete");
    let (_, digest) = operations
        .selections_page_with(None, 10, None, |page, digest, _| {
            Ok::<_, OperationError>(ControlFlow::Continue((page.len(), digest)))
        })
        .unwrap()
        .continue_value()
        .expect("selection page must complete")
        .unwrap();
    let revision = operations
        .project()
        .journal()
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot must complete")
        .revision();
    operations
        .select_native_analysis(input, &[], 5, revision, &human("selection-test", "alice"))
        .unwrap()
        .continue_value()
        .expect("native selection must complete");
    let stale = operations.selections_page_with(None, 10, Some(digest), |_, _, _| {
        Ok::<_, OperationError>(ControlFlow::Continue(()))
    });
    assert!(matches!(stale, Err(OperationError::SelectionStale { .. })));
}
