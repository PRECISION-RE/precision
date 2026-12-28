//! Held and in-bound namespaces side by side, on images large enough that a lowered bound sits above the charges of
//! the run itself.
//!
//! Sizing (measured, then fixed here): producing the analysis of an image charges the run for far more than the entries
//! it keeps, about 100 entries of fixed cost plus 50 for each block, so a bound that holds a namespace out is also a
//! bound its own analysis cannot meet; the neighbours that stay in bound are therefore tiny images, and the held ones
//! are large. The chained image of 2 blocks keeps 9 entries and is produced under an entry count of 200 (not under
//! 160), the chained image of 200 blocks keeps 801 entries and 532,723 bytes, the tail image of 700 reads keeps 704
//! entries and 572,382 bytes and 4 entries once its callee is decided not to return. The recompute adds the charges
//! of its dependency graph (a few entries, about 320 bytes) and the header scratch (208 bytes), well below 400.

use super::super::support::{counting_parts, open};
use super::coordinator::add_upstream_read;
use crate::support::{TestOperations, Workspace, human};
use precision_binary_model::{FileOffset, InputIdentity, StageAddress};
use precision_claims::{Element, FactValue, NamespaceId, ReturnBehavior};
use precision_journal::{NamespaceState, PendingCause, RetentionLimit};
use precision_operations::{NativeProducerError, OperationError};
use precision_resource_bounds::ResourceBounds;
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

/// Entry count below the held chained images (801 entries) and above the charges of an analysis of the in-bound ones.
const LOWERED_ENTRY_COUNT: u64 = 400;

/// Entry count below the tail image (704 entries) and above the charges of the analysis of its shrunk output.
const TAIL_ENTRY_COUNT: u64 = 400;

/// Bytes one block of the chained image takes.
const BLOCK: usize = 16;

/// Code of `blocks` blocks that each call the next and read one address.
pub(super) fn chained_code(blocks: usize) -> Vec<u8> {
    let mut code = vec![0xcc; BLOCK * blocks + 1];
    for block in 0..blocks {
        let at = block * BLOCK;
        code[at..at + 11].copy_from_slice(&[0xe8, 0x0b, 0, 0, 0, 0xa1, 0x28, 0x10, 0x40, 0, 0xc3]);
    }
    code[BLOCK * blocks] = 0xc3;
    code
}

/// Code that calls a function at its end and then reads `reads` times, and the file offset of that function.
fn tail_code(reads: usize) -> (Vec<u8>, u64) {
    let callee = 6 + 5 * reads;
    let mut code = vec![0xe8];
    code.extend_from_slice(&u32::try_from(callee - 5).unwrap().to_le_bytes());
    for _ in 0..reads {
        code.extend_from_slice(&[0xa1, 0x28, 0x10, 0x40, 0]);
    }
    code.extend_from_slice(&[0xc3, 0xc3]);
    let offset = u64::try_from(precision_fixtures::SMALL_IMAGE_CODE_FILE_OFFSET + callee).unwrap();
    (code, offset)
}

/// Loads `code` as an image named `name`, produces and selects its analysis for each of `minimums`, and returns the
/// input with the namespaces.
fn selected_image(
    operations: &TestOperations,
    workspace: &Workspace,
    name: &str,
    code: &[u8],
    minimums: &[u32],
) -> (InputIdentity, Vec<NamespaceId>) {
    let who = human("large-fixture", "alice");
    let (path, input) = workspace.write_image_with_code(name, code);
    operations
        .load_input(&path, &who)
        .unwrap()
        .continue_value()
        .expect("input loading must complete");
    let mut namespaces = Vec::new();
    for minimum in minimums {
        namespaces.push(
            operations
                .produce_native(input, &[], *minimum)
                .unwrap()
                .continue_value()
                .expect("native production must complete")
                .namespace,
        );
        let before = crate::support::complete_status(operations).unwrap();
        operations
            .select_native_analysis(input, &[], *minimum, before.revision, &who)
            .unwrap()
            .continue_value()
            .expect("native selection must complete");
    }
    (input, namespaces)
}

fn plain(workspace: &Workspace) -> TestOperations {
    open(
        workspace,
        counting_parts(&Arc::new(AtomicUsize::new(0))),
        ResourceBounds::default(),
    )
}

fn lowered(workspace: &Workspace, calls: &Arc<AtomicUsize>) -> TestOperations {
    lowered_to(workspace, calls, LOWERED_ENTRY_COUNT)
}

fn lowered_to(workspace: &Workspace, calls: &Arc<AtomicUsize>, entries: u64) -> TestOperations {
    open(
        workspace,
        counting_parts(calls),
        ResourceBounds::builder().entry_count(entries).build(),
    )
}

fn held_by_entry_count(refusal: &OperationError) -> bool {
    matches!(
        refusal,
        OperationError::NativeProducer(NativeProducerError::HeldAboveRetentionBound {
            bound: RetentionLimit::EntryCount,
            ..
        })
    )
}

fn state_of(operations: &TestOperations, namespace: NamespaceId) -> NamespaceState {
    operations
        .project()
        .journal()
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot must complete")
        .namespace_state(namespace)
        .cloned()
        .expect("the namespace has a header")
}

/// Marks `namespaces` as needing reconstruction, so that a recompute runs them.
fn pend_for_reconstruction(operations: &TestOperations, namespaces: &[NamespaceId]) {
    for namespace in namespaces {
        let snapshot = operations
            .project()
            .journal()
            .arbitration_snapshot()
            .unwrap()
            .continue_value()
            .expect("snapshot must complete");
        let recipe = snapshot.complete_catalog_for_tests().namespaces[namespace]
            .recipe()
            .clone();
        let capability = operations
            .project()
            .journal()
            .register_native_producer(recipe)
            .unwrap();
        operations
            .project()
            .journal()
            .producer_pending(
                &capability,
                snapshot.revision(),
                PendingCause::ReconstructionRequired,
            )
            .unwrap()
            .continue_value()
            .expect("pending producer transition must complete");
    }
}

/// A workspace with two held and two in-bound selected namespaces, closed.
fn four() -> (Workspace, Vec<NamespaceId>, Vec<NamespaceId>) {
    let workspace = Workspace::new();
    let operations = plain(&workspace);
    let (_, big) = selected_image(
        &operations,
        &workspace,
        "big.exe",
        &chained_code(200),
        &[4, 5],
    );
    let (_, small) = selected_image(
        &operations,
        &workspace,
        "small.exe",
        &chained_code(2),
        &[4, 5],
    );
    drop(operations);
    (workspace, big, small)
}

#[test]
fn two_held_namespaces_are_refused_per_item_beside_two_in_bound_ones_that_publish() {
    let (workspace, big, small) = four();
    let setup = plain(&workspace);
    pend_for_reconstruction(&setup, &small);
    drop(setup);
    let operations = lowered(&workspace, &Arc::new(AtomicUsize::new(0)));

    let results = operations
        .recompute_selected()
        .unwrap()
        .continue_value()
        .expect("selected recomputation must complete");

    assert_eq!(
        results.len(),
        4,
        "no item is skipped and none stops the run"
    );
    for held in &big {
        let result = results
            .iter()
            .find(|result| result.namespace == *held)
            .unwrap();
        let refusal = result.outcome.as_ref().unwrap_err();
        assert!(held_by_entry_count(refusal), "{refusal:?}");
    }
    for beside in &small {
        let result = results
            .iter()
            .find(|result| result.namespace == *beside)
            .unwrap();
        assert!(result.outcome.is_ok(), "{beside:?}: {:?}", result.outcome);
        assert_eq!(state_of(&operations, *beside), NamespaceState::Current);
    }
}

#[test]
fn a_held_namespace_is_never_analysed_and_a_second_recompute_returns_only_its_refusal() {
    let (workspace, big, _) = four();
    let calls = Arc::new(AtomicUsize::new(0));
    let operations = lowered(&workspace, &calls);
    operations
        .recompute_selected()
        .unwrap()
        .continue_value()
        .expect("selected recomputation must complete");
    let after_first = calls.load(Ordering::SeqCst);

    let again = operations
        .recompute_selected()
        .unwrap()
        .continue_value()
        .expect("selected recomputation must complete");

    assert_eq!(
        calls.load(Ordering::SeqCst),
        after_first,
        "the second recompute analyses nothing: the in-bound ones are current and the held ones are refused"
    );
    assert_eq!(again.len(), big.len(), "{again:?}");
    assert!(
        again
            .iter()
            .all(|result| big.contains(&result.namespace) && result.outcome.is_err())
    );
}

#[test]
fn an_upstream_consumer_of_a_held_namespace_stays_current_through_two_recomputes() {
    let (workspace, big, small) = four();
    let setup = plain(&workspace);
    add_upstream_read(&setup, small[0], big[0]);
    drop(setup);
    let operations = lowered(&workspace, &Arc::new(AtomicUsize::new(0)));

    operations
        .recompute_selected()
        .unwrap()
        .continue_value()
        .expect("selected recomputation must complete");
    operations
        .recompute_selected()
        .unwrap()
        .continue_value()
        .expect("selected recomputation must complete");

    assert_eq!(state_of(&operations, small[0]), NamespaceState::Current);
}

#[test]
fn a_namespace_pending_for_changed_reads_before_the_reopen_is_held_and_not_attempted() {
    let (workspace, big, _) = four();
    let setup = plain(&workspace);
    let snapshot = setup
        .project()
        .journal()
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot must complete");
    let recipe = snapshot.complete_catalog_for_tests().namespaces[&big[0]]
        .recipe()
        .clone();
    let capability = setup
        .project()
        .journal()
        .register_native_producer(recipe)
        .unwrap();
    setup
        .project()
        .journal()
        .producer_pending(&capability, snapshot.revision(), PendingCause::ChangedReads)
        .unwrap()
        .continue_value()
        .expect("pending producer transition must complete");
    drop(snapshot);
    drop(setup);
    let operations = lowered(&workspace, &Arc::new(AtomicUsize::new(0)));

    let results = operations
        .recompute_selected()
        .unwrap()
        .continue_value()
        .expect("selected recomputation must complete");

    let result = results
        .iter()
        .find(|result| result.namespace == big[0])
        .unwrap();
    assert!(held_by_entry_count(result.outcome.as_ref().unwrap_err()));
}

#[test]
fn held_namespaces_on_a_real_cycle_keep_the_cycle_and_its_refusal() {
    let (workspace, big, small) = four();
    let setup = plain(&workspace);
    pend_for_reconstruction(&setup, &small);
    add_upstream_read(&setup, big[0], big[1]);
    add_upstream_read(&setup, big[1], big[0]);
    drop(setup);
    let operations = lowered(&workspace, &Arc::new(AtomicUsize::new(0)));

    let results = operations
        .recompute_selected()
        .unwrap()
        .continue_value()
        .expect("selected recomputation must complete");

    for cyclic in &big {
        let result = results
            .iter()
            .find(|result| result.namespace == *cyclic)
            .unwrap();
        assert!(
            matches!(
                &**result.outcome.as_ref().unwrap_err(),
                OperationError::NativeProducer(NativeProducerError::Dependency(
                    PendingCause::Cycle { .. }
                ))
            ),
            "{:?}",
            result.outcome
        );
        assert!(matches!(
            state_of(&operations, *cyclic),
            NamespaceState::Pending {
                cause: PendingCause::Cycle { .. }
            }
        ));
    }
    for beside in &small {
        let result = results
            .iter()
            .find(|result| result.namespace == *beside)
            .unwrap();
        assert!(result.outcome.is_ok(), "{:?}", result.outcome);
    }
}

#[test]
fn an_explicit_request_whose_output_shrinks_below_the_bound_publishes_the_held_namespace_current() {
    let subscriber = tracing_subscriber::fmt()
        .with_test_writer()
        .with_max_level(tracing::Level::INFO)
        .with_span_events(tracing_subscriber::fmt::format::FmtSpan::CLOSE)
        .finish();
    let _subscriber = tracing::subscriber::set_default(subscriber);
    let workspace = Workspace::new();
    let (code, callee) = tail_code(700);
    let who = human("large-fixture", "alice");
    let setup = plain(&workspace);
    let (input, namespaces) = selected_image(&setup, &workspace, "tail.exe", &code, &[4]);
    let namespace = namespaces[0];
    drop(setup);
    let operations = lowered_to(&workspace, &Arc::new(AtomicUsize::new(0)), TAIL_ENTRY_COUNT);
    let refusals = operations
        .recompute_selected()
        .unwrap()
        .continue_value()
        .expect("selected recomputation must complete");
    assert!(
        held_by_entry_count(refusals[0].outcome.as_ref().unwrap_err()),
        "held before the decision: {refusals:?}"
    );
    let target = Element::new(input, StageAddress::FileImage(FileOffset::new(callee)));
    operations
        .decide_fact(
            target,
            FactValue::NoReturn {
                behavior: ReturnBehavior::DoesNotReturn,
            },
            &who,
        )
        .unwrap()
        .continue_value()
        .expect("fact decision completed");

    operations
        .produce_native(input, &[], 4)
        .unwrap()
        .continue_value()
        .expect("native production must complete");
    let results = operations
        .recompute_selected()
        .unwrap()
        .continue_value()
        .expect("selected recomputation must complete");

    assert!(
        results.iter().all(|result| result.outcome.is_ok()),
        "{results:?}"
    );
    assert_eq!(state_of(&operations, namespace), NamespaceState::Current);
}
