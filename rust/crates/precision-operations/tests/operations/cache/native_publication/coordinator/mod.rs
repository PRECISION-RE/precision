mod admission;
mod blocked_decoder;
mod progress;
mod projection;
mod refusal_assertions;

use super::super::support::{
    changed_build_parts, counting_parts, descriptor, open, open_with_clock, parts,
};
use super::support::selected_native;
use crate::support::{TestOperations, Workspace, human};
use precision_binary_model::InputIdentity;
use precision_claims::{
    AnalysisRequest, NamespaceId, Producer, ProducerName, ProducerVersion, SelectedAnalysis,
    SelectedAnalysisSet,
};
use precision_fixtures::CountingIcedDecoder;
use precision_journal::{ManifestEdit, NamespaceState, PendingCause};
use precision_operations::{InvocationState, NativeProducerError, OperationError};
use precision_reproducibility::ProviderReproducibility;
use precision_resource_bounds::ResourceBounds;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, AtomicUsize},
    mpsc,
};

#[test]
fn restart_recomputes_the_selected_recipe_once_and_keeps_original_invocation_stamps() {
    let workspace = Workspace::new();
    let (operations, _, namespace) = selected_native(&workspace);
    drop(operations);
    let calls = Arc::new(AtomicUsize::new(0));
    let operations = open(
        &workspace,
        changed_build_parts(&calls),
        ResourceBounds::default(),
    );
    let before = crate::support::complete_status(&operations).unwrap();
    let results = operations
        .recompute_selected()
        .unwrap()
        .continue_value()
        .expect("recompute completed");
    assert_eq!(results.len(), 1);
    let result = results[0].outcome.as_ref().unwrap();
    assert_eq!(result.namespace, namespace);
    let status = crate::support::complete_status(&operations).unwrap();
    assert_eq!(status.selected, before.selected);
    assert_eq!(status.revision.canonical, before.revision.canonical);
    assert_eq!(
        status.catalog.namespaces[&namespace].state().clone(),
        NamespaceState::Current
    );
    assert_eq!(status.invocations.len(), 1);
    assert_eq!(status.invocations[0].revision, result.read_revision);
    assert!(
        matches!(&status.invocations[0].state, InvocationState::Completed { outcome } if *outcome == result.publication)
    );
    assert_ne!(status.revision, result.read_revision);
    assert_eq!(
        operations
            .recompute_selected()
            .unwrap()
            .continue_value()
            .expect("recompute completed")
            .len(),
        0
    );
    assert_eq!(
        crate::support::complete_status(&operations)
            .unwrap()
            .revision,
        status.revision
    );
}

#[test]
fn an_unavailable_factory_refuses_only_its_own_selected_item() {
    let workspace = Workspace::new();
    let (operations, input, healthy) = selected_native(&workspace);
    let before = crate::support::complete_status(&operations).unwrap();
    let unavailable = NamespaceId::new(InputIdentity::of_content(
        b"unavailable-coordinator-fixture",
    ));
    let producer = Producer::builder()
        .name(ProducerName::new("unregistered-native-factory").unwrap())
        .version(ProducerVersion::new("fixture-version").unwrap())
        .build();
    let who = operations
        .tracking_level()
        .project(&human("coordinator-test", "alice"));
    let mut selections = before.selected;
    selections.push(
        SelectedAnalysis::builder()
            .namespace(unavailable)
            .request(
                AnalysisRequest::builder()
                    .input(input)
                    .producer(producer.clone())
                    .additional_entries(Vec::new())
                    .minimum_string_characters(4)
                    .build(),
            )
            .selected_by(who.clone())
            .build(),
    );
    operations
        .project()
        .commit_changes_on_view(
            who,
            Vec::new(),
            vec![ManifestEdit::set_selected_analysis(
                SelectedAnalysisSet::new(selections).unwrap(),
            )],
            Vec::new(),
            Some(before.revision),
        )
        .unwrap()
        .continue_value()
        .expect("selection commit must complete");
    drop(operations);
    let operations = open(
        &workspace,
        changed_build_parts(&Arc::new(AtomicUsize::new(0))),
        ResourceBounds::default(),
    );
    let results = operations
        .recompute_selected()
        .unwrap()
        .continue_value()
        .expect("recompute completed");
    assert_eq!(results.len(), 2);
    assert!(
        results
            .iter()
            .find(|result| result.namespace == healthy)
            .unwrap()
            .outcome
            .is_ok()
    );
    let failure = results
        .iter()
        .find(|result| result.namespace == unavailable)
        .unwrap()
        .outcome
        .as_ref()
        .unwrap_err();
    assert!(
        matches!(failure.as_ref(), OperationError::NativeProducer(NativeProducerError::UnavailableProducer { producer: actual }) if *actual == producer)
    );
    let status = crate::support::complete_status(&operations).unwrap();
    assert_eq!(
        status.catalog.namespaces[&healthy].state().clone(),
        NamespaceState::Current
    );
    assert!(!status.catalog.namespaces.contains_key(&unavailable));
    let observation = status
        .invocations
        .iter()
        .find(|observation| observation.namespace == unavailable)
        .unwrap();
    assert!(
        matches!(&observation.state, InvocationState::Refused { cause } if Arc::ptr_eq(cause, failure))
    );
}

#[test]
fn changed_same_name_artifact_is_a_refusal_without_relabeling_the_selected_recipe() {
    let workspace = Workspace::new();
    let (operations, _, namespace) = selected_native(&workspace);
    drop(operations);
    let decoder = CountingIcedDecoder::builder()
        .calls(Arc::new(AtomicUsize::new(0)))
        .reproducibility(ProviderReproducibility::Attested(descriptor(
            "coordinator-changed-artifact",
        )))
        .build();
    let operations = open(
        &workspace,
        parts(Arc::new(decoder)),
        ResourceBounds::default(),
    );
    let before = crate::support::complete_status(&operations).unwrap();
    let results = operations
        .recompute_selected()
        .unwrap()
        .continue_value()
        .expect("recompute completed");
    assert_eq!(results.len(), 1);
    assert!(matches!(results[0].outcome.as_ref().unwrap_err().as_ref(),
        OperationError::NativeProducer(NativeProducerError::RecipeChanged { expected, actual }) if *expected == namespace && *actual != namespace));
    let after = crate::support::complete_status(&operations).unwrap();
    assert_eq!(after.revision, before.revision);
    assert_eq!(after.catalog, before.catalog);
    assert_eq!(after.invocations[0].revision, before.revision);
}

#[test]
fn pending_invocation_is_observable_before_the_actual_decoder_returns() {
    let workspace = Workspace::new();
    let (entered, incoming) = mpsc::channel();
    let (release, released) = mpsc::channel();
    let decoder = blocked_decoder::BlockedDecoder::builder()
        .entered(entered)
        .released(Mutex::new(released))
        .blocked(AtomicBool::new(false))
        .build();
    let operations = open(
        &workspace,
        parts(Arc::new(decoder)),
        ResourceBounds::default(),
    );
    let (path, input) = workspace.write_image("blocked-coordinator.exe");
    operations
        .load_input(&path, &human("coordinator-test", "alice"))
        .unwrap()
        .continue_value()
        .expect("input loading completed");
    let before = crate::support::complete_status(&operations).unwrap();
    operations
        .select_native_analysis(
            input,
            &[],
            4,
            before.revision,
            &human("coordinator-test", "alice"),
        )
        .unwrap()
        .continue_value()
        .expect("selection completed");
    let selected = crate::support::complete_status(&operations).unwrap();
    std::thread::scope(|threads| {
        let running = threads.spawn(|| operations.recompute_selected());
        incoming
            .recv_timeout(std::time::Duration::from_secs(10))
            .unwrap();
        let during = crate::support::complete_status(&operations).unwrap();
        assert_eq!(during.invocations.len(), 1);
        assert!(matches!(
            during.invocations[0].state,
            InvocationState::Invoking
        ));
        assert_eq!(during.invocations[0].revision, during.revision);
        assert_eq!(during.catalog, selected.catalog);
        assert_eq!(during.revision, selected.revision);
        release.send(()).unwrap();
        let results = running
            .join()
            .unwrap()
            .unwrap()
            .continue_value()
            .expect("recomputation completed");
        assert_eq!(results.len(), 1);
        assert_eq!(
            results[0].outcome.as_ref().unwrap().read_revision,
            during.revision
        );
    });
}

/// Loads a small image whose code section holds one `ret` among traps.
fn load_one_return_image(
    workspace: &Workspace,
    operations: &TestOperations,
    name: &str,
) -> InputIdentity {
    let path = workspace.root().join(name);
    let mut image = precision_fixtures::small_image();
    let code = &mut image[precision_fixtures::SMALL_IMAGE_CODE_FILE_OFFSET..];
    code.fill(0xcc);
    code[0] = 0xc3;
    std::fs::write(&path, image).unwrap();
    operations
        .load_input(&path, &human("coordinator-test", "alice"))
        .unwrap()
        .continue_value()
        .expect("input loading completed")
        .image()
        .identity()
}

#[test]
fn cumulative_refusal_precedes_publication_and_preserves_completed_outcomes() {
    let workspace = Workspace::new();
    let bounds = ResourceBounds::builder().entry_count(83).build();
    let calls = Arc::new(AtomicUsize::new(0));
    let operations = open(&workspace, counting_parts(&calls), bounds);
    let input = load_one_return_image(&workspace, &operations, "coordinator-budget.exe");
    operations
        .produce_native(input, &[], 6)
        .unwrap()
        .continue_value()
        .expect("native production completed");
    for minimum in [4, 5] {
        let before = crate::support::complete_status(&operations).unwrap();
        operations
            .select_native_analysis(
                input,
                &[],
                minimum,
                before.revision,
                &human("coordinator-test", "alice"),
            )
            .unwrap()
            .continue_value()
            .expect("selection completed");
    }
    let before = crate::support::complete_status(&operations).unwrap();
    let single_invocation_calls = calls.load(std::sync::atomic::Ordering::SeqCst);
    let failure = operations
        .recompute_selected_with(
            |_| Ok(()),
            |_, _, _, _, _| Ok(()),
            |prepared, _, _| Ok(std::ops::ControlFlow::Continue(prepared.namespace)),
            |batch, budget, _owner| {
                let failure = batch.outcomes.as_ref().unwrap_err();
                assert_eq!(
                    batch.projections,
                    failure
                        .completed
                        .iter()
                        .filter_map(|held| held
                            .outcome
                            .as_ref()
                            .ok()
                            .map(|produced| produced.namespace))
                        .collect::<Vec<_>>()
                );
                assert!(budget.charge::<()>(0).is_err());
                batch.outcomes
            },
        )
        .unwrap()
        .continue_value()
        .expect("recompute completed")
        .unwrap_err();
    assert_eq!(failure.completed.len(), 2);
    assert_eq!(
        failure
            .completed
            .iter()
            .filter(|result| result.outcome.is_ok())
            .count(),
        1
    );
    assert!(
        calls.load(std::sync::atomic::Ordering::SeqCst) - single_invocation_calls
            >= single_invocation_calls * 2
    );
    let refused = failure
        .completed
        .iter()
        .find(|result| result.outcome.is_err())
        .unwrap();
    refusal_assertions::hosted_bound(
        refused.outcome.as_ref().unwrap_err(),
        precision_resource_bounds::ResourceBoundError::LimitReached {
            bound: precision_resource_bounds::ResourceBound::EntryCount,
            limit: 83,
            attempted: 84,
        },
    );
    refusal_assertions::coordination_bound(
        &failure.cause,
        precision_resource_bounds::ResourceBoundError::LimitReached {
            bound: precision_resource_bounds::ResourceBound::EntryCount,
            limit: 83,
            attempted: 84,
        },
    );
    let after = crate::support::complete_status(&operations).unwrap();
    assert_eq!(after.selected, before.selected);
    assert_eq!(after.revision.canonical, before.revision.canonical);
    assert_eq!(
        after.catalog.namespaces.get(&refused.namespace),
        before.catalog.namespaces.get(&refused.namespace)
    );
    assert!(!after.catalog.namespaces.contains_key(&refused.namespace));
}

#[test]
fn a_disappeared_original_input_does_not_prevent_an_independent_selected_result() {
    let workspace = Workspace::new();
    let (operations, missing, _) = selected_native(&workspace);
    let (path, healthy) = workspace.write_image("independent-selected.exe");
    operations
        .load_input(&path, &human("coordinator-test", "alice"))
        .unwrap()
        .continue_value()
        .expect("input loading completed");
    let before = crate::support::complete_status(&operations).unwrap();
    operations
        .select_native_analysis(
            healthy,
            &[],
            4,
            before.revision,
            &human("coordinator-test", "alice"),
        )
        .unwrap()
        .continue_value()
        .expect("selection completed");
    drop(operations);
    std::fs::remove_file(workspace.root().join("reconstructed-native.exe")).unwrap();
    let operations = open(
        &workspace,
        counting_parts(&Arc::new(AtomicUsize::new(0))),
        ResourceBounds::default(),
    );
    let before = crate::support::complete_status(&operations).unwrap();
    let missing_namespace = before
        .selected
        .iter()
        .find(|selection| selection.request.input == missing)
        .unwrap()
        .namespace;
    let healthy_namespace = before
        .selected
        .iter()
        .find(|selection| selection.request.input == healthy)
        .unwrap()
        .namespace;
    let results = operations
        .recompute_selected()
        .unwrap()
        .continue_value()
        .expect("recompute completed");
    assert_eq!(results.len(), 2);
    let failure = results
        .iter()
        .find(|result| result.namespace == missing_namespace)
        .unwrap()
        .outcome
        .as_ref()
        .unwrap_err();
    assert!(
        matches!(failure.as_ref(), OperationError::InputUnreadable { source, .. } if source.kind() == std::io::ErrorKind::NotFound),
        "{failure:?}",
    );
    assert!(
        results
            .iter()
            .find(|result| result.namespace == healthy_namespace)
            .unwrap()
            .outcome
            .is_ok()
    );
    let after = crate::support::complete_status(&operations).unwrap();
    assert_eq!(
        after.catalog.namespaces[&healthy_namespace].state().clone(),
        NamespaceState::Current
    );
    assert_eq!(
        after.catalog.namespaces[&missing_namespace].state().clone(),
        NamespaceState::Pending {
            cause: PendingCause::ReconstructionRequired
        }
    );
    assert_eq!(after.revision.canonical, before.revision.canonical);
    assert_eq!(after.selected, before.selected);
}

#[test]
fn a_completed_selected_batch_does_not_charge_another_unused_dependency_graph() {
    let workspace = Workspace::new();
    let bounds = ResourceBounds::builder().entry_count(88).build();
    let operations = open(
        &workspace,
        counting_parts(&Arc::new(AtomicUsize::new(0))),
        bounds,
    );
    let input = load_one_return_image(&workspace, &operations, "completed-coordinator-budget.exe");
    for minimum in [4, 5] {
        let before = crate::support::complete_status(&operations).unwrap();
        operations
            .select_native_analysis(
                input,
                &[],
                minimum,
                before.revision,
                &human("coordinator-test", "alice"),
            )
            .unwrap()
            .continue_value()
            .expect("selection completed");
    }
    let results = operations
        .recompute_selected()
        .unwrap()
        .continue_value()
        .expect("recompute completed");
    assert_eq!(results.len(), 2);
    assert!(results.iter().all(|result| result.outcome.is_ok()));
    let before = crate::support::complete_status(&operations).unwrap();
    assert_eq!(
        operations
            .recompute_selected()
            .unwrap()
            .continue_value()
            .expect("recompute completed")
            .len(),
        0
    );
    assert_eq!(
        crate::support::complete_status(&operations)
            .unwrap()
            .revision,
        before.revision
    );
}

#[test]
fn an_unjustified_selected_cycle_keeps_its_typed_refusals_and_runs_an_independent_scope() {
    let workspace = Workspace::new();
    let operations = open(
        &workspace,
        counting_parts(&Arc::new(AtomicUsize::new(0))),
        ResourceBounds::default(),
    );
    let (path, input) = workspace.write_image("cyclic-selected.exe");
    operations
        .load_input(&path, &human("coordinator-test", "alice"))
        .unwrap()
        .continue_value()
        .expect("input loading completed");
    let first = operations
        .produce_native(input, &[], 4)
        .unwrap()
        .continue_value()
        .expect("native production completed")
        .namespace;
    let second = operations
        .produce_native(input, &[], 5)
        .unwrap()
        .continue_value()
        .expect("native production completed")
        .namespace;
    for minimum in [4, 5, 6] {
        let before = crate::support::complete_status(&operations).unwrap();
        operations
            .select_native_analysis(
                input,
                &[],
                minimum,
                before.revision,
                &human("coordinator-test", "alice"),
            )
            .unwrap()
            .continue_value()
            .expect("selection completed");
    }
    for (consumer, provider) in [(first, second), (second, first)] {
        add_upstream_read(&operations, consumer, provider);
    }
    let before = crate::support::complete_status(&operations).unwrap();
    for namespace in [first, second] {
        assert!(
            matches!(&before.catalog.namespaces[&namespace].state().clone(),
            NamespaceState::Pending { cause: PendingCause::Cycle { namespaces } } if namespaces.contains(&first) && namespaces.contains(&second))
        );
    }
    let results = operations
        .recompute_selected()
        .unwrap()
        .continue_value()
        .expect("recompute completed");
    assert_eq!(results.len(), 3);
    for namespace in [first, second] {
        let failure = results
            .iter()
            .find(|result| result.namespace == namespace)
            .unwrap()
            .outcome
            .as_ref()
            .unwrap_err();
        assert!(
            matches!(failure.as_ref(), OperationError::NativeProducer(NativeProducerError::Dependency(
            PendingCause::Cycle { namespaces })) if namespaces.contains(&first) && namespaces.contains(&second))
        );
    }
    let healthy = results
        .iter()
        .find(|result| result.outcome.is_ok())
        .unwrap();
    let after = crate::support::complete_status(&operations).unwrap();
    assert_eq!(
        after.catalog.namespaces[&healthy.namespace].state().clone(),
        NamespaceState::Current
    );
    assert_eq!(
        after.catalog.namespaces[&first].state().clone(),
        before.catalog.namespaces[&first].state().clone()
    );
    assert_eq!(
        after.catalog.namespaces[&second].state().clone(),
        before.catalog.namespaces[&second].state().clone()
    );
    assert_eq!(after.selected, before.selected);
    assert_eq!(after.revision.canonical, before.revision.canonical);
}

pub(super) fn add_upstream_read(
    operations: &TestOperations,
    consumer: NamespaceId,
    provider: NamespaceId,
) {
    // The complete read: the consumer is rebuilt in full below.
    let snapshot = operations
        .project()
        .journal()
        .complete_analysis_status_for_tests()
        .unwrap()
        .continue_value()
        .expect("analysis status completed")
        .arbitration;
    let held = &snapshot.complete_catalog_for_tests().namespaces[&consumer];
    let capability = operations
        .project()
        .journal()
        .register_native_producer(held.recipe().clone())
        .unwrap();
    let mut selectors: Vec<_> = held
        .reads()
        .unwrap()
        .observations()
        .iter()
        .map(|read| read.selector().clone())
        .collect();
    selectors.push(precision_claims::ReadSelector::Upstream {
        namespace: provider,
    });
    let full = held.to_full(consumer).unwrap();
    let (resources, context) = super::support::retained_publication_run(operations.bounds(), &full);
    let std::ops::ControlFlow::Continue(reads) =
        snapshot.read_certificate(&selectors, &context).unwrap()
    else {
        panic!("certificate construction stopped without a reported failure")
    };
    operations
        .project()
        .journal()
        .publish_namespace_fixture(
            &capability,
            snapshot.revision(),
            held.claims().unwrap_or_default().to_vec(),
            reads,
            held.qualification().unwrap().clone(),
            &precision_journal::PublicationResources::builder()
                .producer(&resources)
                .build(),
        )
        .unwrap()
        .continue_value()
        .expect("namespace publication completed");
}

#[test]
fn a_stale_unrelated_canonical_edit_reexecutes_without_a_false_repeated_state_refusal() {
    let workspace = Workspace::new();
    let (entered, incoming) = mpsc::channel();
    let (release, released) = mpsc::channel();
    let decoder = blocked_decoder::BlockedDecoder::builder()
        .entered(entered)
        .released(Mutex::new(released))
        .blocked(AtomicBool::new(false))
        .build();
    let operations = open(
        &workspace,
        parts(Arc::new(decoder)),
        ResourceBounds::default(),
    );
    let (path, input) = workspace.write_image("stale-coordinator.exe");
    operations
        .load_input(&path, &human("coordinator-test", "alice"))
        .unwrap()
        .continue_value()
        .expect("input loading completed");
    let before = crate::support::complete_status(&operations).unwrap();
    operations
        .select_native_analysis(
            input,
            &[],
            4,
            before.revision,
            &human("coordinator-test", "alice"),
        )
        .unwrap()
        .continue_value()
        .expect("selection completed");
    std::thread::scope(|threads| {
        let running = threads.spawn(|| operations.recompute_selected());
        incoming
            .recv_timeout(std::time::Duration::from_secs(10))
            .unwrap();
        let examined = crate::support::complete_status(&operations)
            .unwrap()
            .revision;
        operations
            .rename_function(
                crate::support::element(input, 0x0040_1000),
                "independent_name",
                &human("coordinator-test", "bob"),
            )
            .unwrap()
            .continue_value()
            .expect("rename completed");
        let edited = crate::support::complete_status(&operations)
            .unwrap()
            .revision;
        assert_ne!(edited.canonical, examined.canonical);
        release.send(()).unwrap();
        let results = running
            .join()
            .unwrap()
            .unwrap()
            .continue_value()
            .expect("recompute completed");
        assert_eq!(results.len(), 2);
        let stale = results[0].outcome.as_ref().unwrap();
        assert!(matches!(
            stale.publication,
            precision_journal::PublicationOutcome::Stale { .. }
        ));
        assert_eq!(stale.read_revision, examined);
        let current = results[1].outcome.as_ref().unwrap();
        assert!(matches!(
            current.publication,
            precision_journal::PublicationOutcome::Stored { .. }
        ));
        assert_eq!(current.read_revision.canonical, edited.canonical);
        let after = crate::support::complete_status(&operations).unwrap();
        assert_eq!(
            after.catalog.namespaces[&current.namespace].state().clone(),
            NamespaceState::Current
        );
        assert_eq!(after.invocations[0].revision, current.read_revision);
    });
}
