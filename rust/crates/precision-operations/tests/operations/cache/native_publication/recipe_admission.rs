use super::super::support::parts_with_native_artifact;
use super::panicking_attestation_decoder::PanickingAttestationDecoder;
use super::timed_decoder::TimedDecoder;
use super::{open, open_with_clock, parts};
use crate::support::{Workspace, human};
use precision_clock::{Clock, ManualClock};
use precision_operations::OperationError;
use precision_pass_host::PassFailureKind;
use precision_resource_bounds::ResourceBounds;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::time::Duration;

fn timed_operations(
    workspace: &Workspace,
    limit_ms: u64,
    delayed: &Arc<AtomicBool>,
    clock: &Arc<ManualClock>,
    native: &str,
) -> crate::support::TestOperations {
    let decoder = TimedDecoder::builder()
        .delayed(Arc::clone(delayed))
        .delay(Duration::ZERO)
        .attestation_delay(Duration::from_millis(4))
        .clock(Arc::clone(clock))
        .build();
    open_with_clock(
        workspace,
        parts_with_native_artifact(Arc::new(decoder), native),
        ResourceBounds::builder()
            .pass_time_budget_ms(limit_ms)
            .build(),
        Arc::clone(clock) as Arc<dyn Clock>,
    )
}

#[test]
fn native_recipe_observes_provider_attestation_time_before_acceptance() {
    for (limit_ms, refused) in [(3, true), (5, false)] {
        let workspace = Workspace::new();
        let delayed = Arc::new(AtomicBool::new(false));
        let clock = Arc::new(ManualClock::new());
        let operations = timed_operations(
            &workspace,
            limit_ms,
            &delayed,
            &clock,
            "trusted-complete-test-composition-a",
        );
        let (path, input) = workspace.write_image("recipe-deadline.exe");
        operations
            .load_input(&path, &human("recipe-admission", "alice"))
            .unwrap()
            .continue_value()
            .expect("input loading must complete");
        let before = crate::support::complete_status(&operations).unwrap();
        delayed.store(true, Ordering::SeqCst);
        let outcome = operations.native_recipe(input, &[], 4);
        if refused {
            let OperationError::Pass(failure) =
                outcome.expect_err("an expired recipe was accepted")
            else {
                panic!("expected a hosted recipe deadline refusal");
            };
            assert!(matches!(
                failure.kind(),
                PassFailureKind::BudgetExceeded { budget, elapsed }
                    if *budget == Duration::from_millis(3)
                        && *elapsed == Duration::from_millis(4)
            ));
        } else {
            assert!(outcome.is_ok(), "admitting deadline refused: {outcome:?}");
        }
        delayed.store(false, Ordering::SeqCst);
        assert!(operations.native_recipe(input, &[], 4).is_ok());
        let after = crate::support::complete_status(&operations).unwrap();
        assert_eq!(after.revision, before.revision);
        assert_eq!(after.catalog, before.catalog);
        assert_eq!(after.selected, before.selected);
    }
}

#[test]
fn a_recipe_attestation_panic_is_contained_and_clears_the_host_record() {
    let workspace = Workspace::new();
    let panics = Arc::new(AtomicBool::new(false));
    let operations = open(
        &workspace,
        parts(Arc::new(PanickingAttestationDecoder {
            panics: Arc::clone(&panics),
        })),
        ResourceBounds::default(),
    );
    let (path, input) = workspace.write_image("recipe-attestation-panic.exe");
    operations
        .load_input(&path, &human("recipe-admission", "alice"))
        .unwrap()
        .continue_value()
        .expect("input loading must complete");
    let before = crate::support::complete_status(&operations).unwrap();
    panics.store(true, Ordering::SeqCst);
    let OperationError::Pass(failure) = operations.native_recipe(input, &[], 4).unwrap_err() else {
        panic!("expected contained recipe attestation panic");
    };
    assert!(matches!(failure.kind(), PassFailureKind::Panicked { .. }));
    panics.store(false, Ordering::SeqCst);
    assert!(operations.native_recipe(input, &[], 4).is_ok());
    let after = crate::support::complete_status(&operations).unwrap();
    assert_eq!(after.revision, before.revision);
    assert_eq!(after.catalog, before.catalog);
    drop(operations);
    assert_eq!(workspace.operations().disabled_at_start(), []);
}

#[test]
fn selected_recipe_reconstruction_keeps_the_original_batch_deadline() {
    let workspace = Workspace::new();
    let delayed = Arc::new(AtomicBool::new(false));
    let clock = Arc::new(ManualClock::new());
    let operations = timed_operations(
        &workspace,
        5,
        &delayed,
        &clock,
        "trusted-complete-test-composition-a",
    );
    let (path, input) = workspace.write_image("selected-recipe-deadline.exe");
    let actor = human("recipe-admission", "alice");
    operations
        .load_input(&path, &actor)
        .unwrap()
        .continue_value()
        .expect("input loading must complete");
    let namespace = operations
        .produce_native(input, &[], 4)
        .unwrap()
        .continue_value()
        .expect("native production must complete")
        .namespace;
    let revision = crate::support::complete_status(&operations)
        .unwrap()
        .revision;
    operations
        .select_native_analysis(input, &[], 4, revision, &actor)
        .unwrap()
        .continue_value()
        .expect("native selection must complete");
    drop(operations);
    let operations = timed_operations(
        &workspace,
        5,
        &delayed,
        &clock,
        "trusted-complete-test-composition-b",
    );
    let before = crate::support::complete_status(&operations).unwrap();
    assert_ne!(
        before.catalog.namespaces[&namespace].state().clone(),
        precision_journal::NamespaceState::Current
    );
    delayed.store(true, Ordering::SeqCst);
    let outcome = operations.recompute_selected_with(
        |_| {
            clock.advance(Duration::from_millis(2));
            Ok(())
        },
        |_, _, _, _, _| Ok(()),
        |_, _, _| -> Result<std::ops::ControlFlow<()>, OperationError> {
            panic!("expired recipe must not reach native projection")
        },
        |batch, _, _owner| {
            assert!(batch.outcomes.is_err());
            assert_eq!(batch.projections, []);
        },
    );
    assert!(matches!(outcome, Ok(std::ops::ControlFlow::Continue(()))));
    delayed.store(false, Ordering::SeqCst);
    let after = crate::support::complete_status(&operations).unwrap();
    assert_eq!(after.revision, before.revision);
    assert_eq!(after.catalog, before.catalog);
    assert_eq!(after.selected, before.selected);
    assert_eq!(
        operations
            .recompute_selected()
            .unwrap()
            .continue_value()
            .expect("selected recomputation must complete")
            .len(),
        1
    );
}
