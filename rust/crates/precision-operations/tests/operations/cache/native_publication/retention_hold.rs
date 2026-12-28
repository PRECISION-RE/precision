//! A selected namespace whose stored output exceeds a per-namespace bound lowered after its admission is held without
//! an attempt: it is refused per item naming the bound, nothing is analysed, the derived revision does not move, and
//! a bound that admits it again releases it so the next recompute publishes it.

use super::super::support::{counting_parts, open};
use super::support::selected_native;
use crate::support::{TestOperations, Workspace};
use precision_journal::{NamespaceState, PendingCause, PublicationOutcome, RetentionLimit};
use precision_operations::{NativeProducerError, OperationError};
use precision_resource_bounds::ResourceBounds;
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

/// The pass memory the selected namespace retains, as its header records it.
fn bytes_of(operations: &TestOperations, namespace: precision_claims::NamespaceId) -> u64 {
    operations
        .project()
        .journal()
        .namespace_summaries_page(None, None, 16)
        .unwrap()
        .continue_value()
        .expect("namespace summary must complete")
        .items
        .into_iter()
        .find(|summary| summary.namespace == namespace)
        .expect("the namespace has a header")
        .memory
}

#[test]
fn a_selected_namespace_above_a_lowered_pass_memory_is_refused_per_item_and_never_attempted() {
    let workspace = Workspace::new();
    let (operations, _, namespace) = selected_native(&workspace);
    let bytes = bytes_of(&operations, namespace);
    assert!(bytes > 1, "the namespace must retain rows");
    drop(operations);
    let calls = Arc::new(AtomicUsize::new(0));
    let lowered = ResourceBounds::builder()
        .pass_memory_bytes(bytes - 1)
        .build();
    let reopened = open(&workspace, counting_parts(&calls), lowered);
    let before = reopened
        .project()
        .journal()
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot completed")
        .revision();
    calls.store(0, Ordering::SeqCst);

    let results = reopened
        .recompute_selected()
        .unwrap()
        .continue_value()
        .expect("recompute completed");

    assert_eq!(results.len(), 1);
    let refusal = results[0].outcome.as_ref().unwrap_err();
    let OperationError::NativeProducer(NativeProducerError::HeldAboveRetentionBound {
        namespace: held,
        bound,
        limit,
        measure,
    }) = &**refusal
    else {
        panic!("the namespace is held, not attempted: {refusal:?}");
    };
    assert_eq!(*held, namespace);
    assert_eq!(*bound, RetentionLimit::PassMemory);
    assert_eq!((*limit, *measure), (bytes - 1, bytes));
    assert_eq!(calls.load(Ordering::SeqCst), 0, "nothing was analysed");
    let after = reopened
        .project()
        .journal()
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot completed");
    assert_eq!(
        after.revision(),
        before,
        "an idle recompute advances no derived revision"
    );
    assert_eq!(
        after.namespace_state(namespace).cloned(),
        Some(NamespaceState::Pending {
            cause: PendingCause::RetentionBound {
                limit: RetentionLimit::PassMemory
            }
        })
    );
}

#[test]
fn a_bound_that_admits_the_namespace_again_releases_it_and_the_next_recompute_publishes_it() {
    let workspace = Workspace::new();
    let (operations, _, namespace) = selected_native(&workspace);
    let bytes = bytes_of(&operations, namespace);
    drop(operations);
    let lowered = open(
        &workspace,
        counting_parts(&Arc::new(AtomicUsize::new(0))),
        ResourceBounds::builder()
            .pass_memory_bytes(bytes - 1)
            .build(),
    );
    lowered
        .recompute_selected()
        .unwrap()
        .continue_value()
        .expect("recompute completed");
    drop(lowered);

    let raised = open(
        &workspace,
        counting_parts(&Arc::new(AtomicUsize::new(0))),
        ResourceBounds::default(),
    );
    let released = raised
        .project()
        .journal()
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot completed")
        .namespace_state(namespace)
        .cloned();
    let results = raised
        .recompute_selected()
        .unwrap()
        .continue_value()
        .expect("recompute completed");

    assert_eq!(
        released,
        Some(NamespaceState::Pending {
            cause: PendingCause::ReconstructionRequired
        }),
        "the open that carries the raised bound releases the namespace"
    );
    assert_eq!(results.len(), 1);
    assert!(matches!(
        results[0].outcome.as_ref().unwrap().publication,
        PublicationOutcome::Stored { .. }
    ));
}

#[test]
fn an_explicit_recompute_of_the_held_namespace_is_refused_naming_the_bound_and_changes_nothing() {
    let workspace = Workspace::new();
    let (operations, input, namespace) = selected_native(&workspace);
    let bytes = bytes_of(&operations, namespace);
    drop(operations);
    let lowered = open(
        &workspace,
        counting_parts(&Arc::new(AtomicUsize::new(0))),
        ResourceBounds::builder()
            .pass_memory_bytes(bytes - 1)
            .build(),
    );
    lowered
        .recompute_selected()
        .unwrap()
        .continue_value()
        .expect("recompute completed");
    let held = lowered
        .project()
        .journal()
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot completed");
    let before = (held.revision(), held.namespace_state(namespace).cloned());
    drop(held);

    let refused = lowered.produce_native(input, &[], 4).unwrap_err();

    let mut cause: &(dyn std::error::Error + 'static) = &refused;
    let mut bounded = false;
    loop {
        bounded |= matches!(
            cause.downcast_ref::<precision_resource_bounds::ResourceBoundError>(),
            Some(
                precision_resource_bounds::ResourceBoundError::LimitReached {
                    bound: precision_resource_bounds::ResourceBound::PassMemory,
                    ..
                }
            )
        );
        match cause.source() {
            Some(next) => cause = next,
            None => break,
        }
    }
    assert!(bounded, "the refusal names the bound: {refused:?}");
    let after = lowered
        .project()
        .journal()
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot completed");
    assert_eq!(
        (after.revision(), after.namespace_state(namespace).cloned()),
        before
    );
}
