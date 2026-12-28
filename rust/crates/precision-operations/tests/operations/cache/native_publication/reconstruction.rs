use super::super::support::{counting_parts, descriptor, open, parts};
use super::support::selected_native;
use crate::support::{Workspace, human};
use precision_binary_model::InputIdentity;
use precision_clock::SystemClock;
use precision_fixtures::CountingIcedDecoder;
use precision_journal::{NamespaceState, PendingCause, PublicationOutcome};
use precision_operations::{OperationsConfig, StaticCacheOutcome};
use precision_pass_host::InFlightRecord;
use precision_reproducibility::ProviderReproducibility;
use precision_resource_bounds::ResourceBounds;
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

/// Witness of the report the analysis served, whether it was reused or published.
fn served_witness(cache: &StaticCacheOutcome) -> InputIdentity {
    match cache {
        StaticCacheOutcome::Hit { witness } | StaticCacheOutcome::Published { witness, .. } => {
            *witness
        }
        uncached @ StaticCacheOutcome::Uncached { .. } => {
            panic!("the analysis must serve its report: {uncached:?}")
        }
    }
}

#[test]
fn selected_restart_requires_actual_reconstruction_before_restoring_current_support() {
    let workspace = Workspace::new();
    let (operations, input, namespace) = selected_native(&workspace);
    let before = operations
        .project()
        .journal()
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot completed");
    let held = before.complete_catalog_for_tests().namespaces[&namespace].clone();
    assert_eq!(held.state().clone(), NamespaceState::Current);
    assert_eq!(before.current_claims(), held.claims().unwrap_or_default());
    drop(operations);
    let reopened = open(
        &workspace,
        super::super::support::changed_build_parts(&Arc::new(AtomicUsize::new(0))),
        ResourceBounds::default(),
    );
    let pending = reopened
        .project()
        .journal()
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot completed");
    let retained = &pending.complete_catalog_for_tests().namespaces[&namespace];
    assert_eq!(
        retained.state().clone(),
        NamespaceState::Pending {
            cause: PendingCause::ReconstructionRequired
        }
    );
    assert_eq!(pending.current_claims(), [] as [precision_claims::Claim; 0]);
    assert_eq!(
        retained.claims().unwrap_or_default(),
        held.claims().unwrap_or_default()
    );
    assert_eq!(retained.recipe(), held.recipe());
    assert_eq!(pending.manifest(), before.manifest());
    assert_eq!(pending.sequence(), before.sequence());
    assert_ne!(pending.revision().derived, before.revision().derived);
    let rebuilt = reopened
        .produce_native(input, &[], 4)
        .unwrap()
        .continue_value()
        .expect("native production completed");
    assert_eq!(rebuilt.namespace, namespace);
    assert!(matches!(
        rebuilt.publication,
        PublicationOutcome::Stored { .. }
    ));
    let after = reopened
        .project()
        .journal()
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot completed");
    assert_eq!(
        after.complete_catalog_for_tests().namespaces[&namespace]
            .state()
            .clone(),
        NamespaceState::Current
    );
    assert_eq!(after.current_claims(), held.claims().unwrap_or_default());
    assert_eq!(after.sequence(), before.sequence());
    assert_eq!(after.manifest(), before.manifest());
}

#[test]
fn changed_same_name_provider_cannot_restore_the_original_selected_scope() {
    let workspace = Workspace::new();
    let (operations, input, namespace) = selected_native(&workspace);
    let before = operations
        .project()
        .journal()
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot completed");
    let original = before.complete_catalog_for_tests().namespaces[&namespace].clone();
    drop(operations);
    let decoder = CountingIcedDecoder::builder()
        .calls(Arc::new(AtomicUsize::new(0)))
        .reproducibility(ProviderReproducibility::Attested(descriptor(
            "different-reconstruction-decoder",
        )))
        .build();
    let reopened = open(
        &workspace,
        parts(Arc::new(decoder)),
        ResourceBounds::default(),
    );
    let produced = reopened
        .produce_native(input, &[], 4)
        .unwrap()
        .continue_value()
        .expect("native production completed");
    assert_ne!(produced.namespace, namespace);
    let after = reopened
        .project()
        .journal()
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot completed");
    assert_eq!(
        after.complete_catalog_for_tests().namespaces[&namespace]
            .state()
            .clone(),
        NamespaceState::Pending {
            cause: PendingCause::ReconstructionRequired
        }
    );
    assert_eq!(
        after.complete_catalog_for_tests().namespaces[&namespace]
            .claims()
            .unwrap_or_default(),
        original.claims().unwrap_or_default()
    );
    assert_eq!(
        after.complete_catalog_for_tests().namespaces[&produced.namespace]
            .state()
            .clone(),
        NamespaceState::Current
    );
    assert_eq!(after.current_claims(), [] as [precision_claims::Claim; 0]);
    assert_eq!(after.manifest(), before.manifest());
    assert_eq!(after.sequence(), before.sequence());
}

#[test]
fn selected_restart_with_an_unchanged_build_keeps_current_support_without_reconstruction() {
    let workspace = Workspace::new();
    let (operations, input, namespace) = selected_native(&workspace);
    let before = operations
        .project()
        .journal()
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot completed");
    let held = before.complete_catalog_for_tests().namespaces[&namespace].clone();
    let published = operations
        .analyze_static_cached(input, &[], 4)
        .unwrap()
        .continue_value()
        .expect("analysis completed");
    let witness = served_witness(published.cache());
    drop(operations);
    let calls = Arc::new(AtomicUsize::new(0));
    let reopened = open(
        &workspace,
        counting_parts(&calls),
        ResourceBounds::default(),
    );
    let after = reopened
        .project()
        .journal()
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot completed");
    let restored = &after.complete_catalog_for_tests().namespaces[&namespace];
    assert_eq!(restored.state().clone(), NamespaceState::Current);
    assert_eq!(after.current_claims(), held.claims().unwrap_or_default());
    assert_eq!(after.revision().derived, before.revision().derived);
    assert_eq!(after.sequence(), before.sequence());
    assert_eq!(calls.load(Ordering::SeqCst), 0);
    let hit = reopened
        .analyze_static_cached(input, &[], 4)
        .unwrap()
        .continue_value()
        .expect("analysis completed");
    assert!(
        matches!(hit.cache(), StaticCacheOutcome::Hit { witness: reused } if *reused == witness),
        "a validated reopen keeps the cached report reusable: {:?}",
        hit.cache()
    );
    assert_eq!(calls.load(Ordering::SeqCst), 0);
    assert_eq!(
        reopened
            .recompute_selected()
            .unwrap()
            .continue_value()
            .expect("recompute completed")
            .len(),
        0
    );
}

#[test]
fn selected_restart_in_safe_mode_requires_reconstruction_under_an_unchanged_build() {
    let workspace = Workspace::new();
    let (operations, _input, namespace) = selected_native(&workspace);
    drop(operations);
    let safe = workspace.operations_with(
        precision_operations::OperationsConfig::builder()
            .safe_mode(true)
            .build(),
    );
    let after = safe
        .project()
        .journal()
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot completed");
    assert_eq!(
        after.complete_catalog_for_tests().namespaces[&namespace]
            .state()
            .clone(),
        NamespaceState::Pending {
            cause: PendingCause::ReconstructionRequired
        }
    );
}

#[test]
fn selected_restart_in_safe_mode_keeps_an_unchanged_report_reusable_without_decoding() {
    let workspace = Workspace::new();
    let (operations, input, namespace) = selected_native(&workspace);
    let published = operations
        .analyze_static_cached(input, &[], 4)
        .unwrap()
        .continue_value()
        .expect("analysis completed");
    let witness = served_witness(published.cache());
    let before = operations
        .project()
        .journal()
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot completed");
    drop(operations);
    let calls = Arc::new(AtomicUsize::new(0));
    let safe = workspace.operations_with_clock(
        OperationsConfig::builder().safe_mode(true).build(),
        counting_parts(&calls),
        Arc::new(SystemClock),
    );
    let flipped = safe
        .project()
        .journal()
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot completed");
    assert_eq!(
        flipped.complete_catalog_for_tests().namespaces[&namespace]
            .state()
            .clone(),
        NamespaceState::Pending {
            cause: PendingCause::ReconstructionRequired
        }
    );
    assert_ne!(flipped.revision().derived, before.revision().derived);
    let hit = safe
        .analyze_static_cached(input, &[], 4)
        .unwrap()
        .continue_value()
        .expect("analysis completed");
    assert!(
        matches!(hit.cache(), StaticCacheOutcome::Hit { witness: reused } if *reused == witness),
        "the safe-mode open leaves the input's report reusable: {:?}",
        hit.cache()
    );
    assert_eq!(calls.load(Ordering::SeqCst), 0);
}

#[test]
fn selected_restart_with_a_changed_second_input_keeps_the_first_report_reusable() {
    let workspace = Workspace::new();
    let (operations, input, _namespace) = selected_native(&workspace);
    let published = operations
        .analyze_static_cached(input, &[], 4)
        .unwrap()
        .continue_value()
        .expect("analysis completed");
    let witness = served_witness(published.cache());
    let who = human("reconstruction-test", "alice");
    let second_path = workspace.root().join("second-native.exe");
    std::fs::write(&second_path, precision_fixtures::small_image()).unwrap();
    let second = operations
        .load_input(&second_path, &who)
        .unwrap()
        .continue_value()
        .expect("input loading completed")
        .image()
        .identity();
    let second_namespace = operations
        .produce_native(second, &[], 4)
        .unwrap()
        .continue_value()
        .expect("native production completed")
        .namespace;
    let before = operations
        .project()
        .journal()
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot completed");
    operations
        .select_native_analysis(second, &[], 4, before.revision(), &who)
        .unwrap()
        .continue_value()
        .expect("selection completed");
    let selected = operations
        .project()
        .journal()
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot completed");
    drop(operations);
    std::fs::write(&second_path, precision_fixtures::switch_image()).unwrap();
    let calls = Arc::new(AtomicUsize::new(0));
    let reopened = open(
        &workspace,
        counting_parts(&calls),
        ResourceBounds::default(),
    );
    let changed = reopened
        .project()
        .journal()
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot completed");
    assert_eq!(
        changed.complete_catalog_for_tests().namespaces[&second_namespace]
            .state()
            .clone(),
        NamespaceState::Pending {
            cause: PendingCause::ReconstructionRequired
        }
    );
    assert_ne!(changed.revision().derived, selected.revision().derived);
    let hit = reopened
        .analyze_static_cached(input, &[], 4)
        .unwrap()
        .continue_value()
        .expect("analysis completed");
    assert!(
        matches!(hit.cache(), StaticCacheOutcome::Hit { witness: reused } if *reused == witness),
        "a changed second input leaves the first input's report reusable: {:?}",
        hit.cache()
    );
    assert_eq!(calls.load(Ordering::SeqCst), 0);
}

#[test]
fn an_in_flight_survivor_of_any_execution_path_pass_flips_the_selected_namespace() {
    for pass in [
        precision_operations::constants::READ_INPUT_PASS_NAME,
        precision_operations::constants::LOAD_PASS_NAME,
        precision_operations::constants::NATIVE_RECIPE_PASS_NAME,
        precision_static_analysis::RECURSIVE_ANALYSIS_PASS_NAME,
    ] {
        let workspace = Workspace::new();
        let (operations, _input, namespace) = selected_native(&workspace);
        drop(operations);
        let record = precision_operations::FileInFlightRecord::new(
            workspace.root().join(".precision").join("in-flight.json"),
        );
        record
            .begin(&precision_pass_host::PassIdentity::built_in(pass).unwrap())
            .unwrap();
        drop(record);
        let reopened = open(
            &workspace,
            counting_parts(&Arc::new(AtomicUsize::new(0))),
            ResourceBounds::default(),
        );
        let after = reopened
            .project()
            .journal()
            .arbitration_snapshot()
            .unwrap()
            .continue_value()
            .expect("snapshot completed");
        assert_eq!(
            after.complete_catalog_for_tests().namespaces[&namespace]
                .state()
                .clone(),
            NamespaceState::Pending {
                cause: PendingCause::ReconstructionRequired
            },
            "an in-flight survivor of {pass} must flip the selected namespace"
        );
    }
}

#[test]
fn a_flip_an_invoking_recompute_and_an_equal_restore_keep_a_native_only_report_reusable() {
    let workspace = Workspace::new();
    let (operations, input, namespace) = selected_native(&workspace);
    let published = operations
        .analyze_static_cached(input, &[], 4)
        .unwrap()
        .continue_value()
        .expect("analysis completed");
    let witness = served_witness(published.cache());
    drop(operations);
    let flipped_calls = Arc::new(AtomicUsize::new(0));
    let safe = workspace.operations_with_clock(
        OperationsConfig::builder().safe_mode(true).build(),
        counting_parts(&flipped_calls),
        Arc::new(SystemClock),
    );
    let flipped = safe
        .project()
        .journal()
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot completed");
    assert_eq!(
        flipped.complete_catalog_for_tests().namespaces[&namespace]
            .state()
            .clone(),
        NamespaceState::Pending {
            cause: PendingCause::ReconstructionRequired
        }
    );
    let hit = safe
        .analyze_static_cached(input, &[], 4)
        .unwrap()
        .continue_value()
        .expect("analysis completed");
    assert!(
        matches!(hit.cache(), StaticCacheOutcome::Hit { witness: reused } if *reused == witness),
        "a derived flip changes no NoReturn fact of a native-only output: {:?}",
        hit.cache()
    );
    drop(safe);
    let reopened = open(
        &workspace,
        counting_parts(&Arc::new(AtomicUsize::new(0))),
        ResourceBounds::default(),
    );
    let recomputed = reopened
        .recompute_selected()
        .unwrap()
        .continue_value()
        .expect("recompute completed");
    assert_eq!(recomputed.len(), 1);
    let restored = reopened
        .project()
        .journal()
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot completed");
    assert_eq!(
        restored.complete_catalog_for_tests().namespaces[&namespace]
            .state()
            .clone(),
        NamespaceState::Current
    );
    let hit = reopened
        .analyze_static_cached(input, &[], 4)
        .unwrap()
        .continue_value()
        .expect("analysis completed");
    assert!(
        matches!(hit.cache(), StaticCacheOutcome::Hit { witness: reused } if *reused == witness),
        "an invoking recompute restores the same native-only NoReturn set: {:?}",
        hit.cache()
    );
}

#[test]
fn a_changed_realisation_with_equal_content_backdates_the_read_revision() {
    let workspace = Workspace::new();
    let (operations, input, namespace) = selected_native(&workspace);
    let before = operations
        .project()
        .journal()
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot completed");
    let held = before.complete_catalog_for_tests().namespaces[&namespace].clone();
    drop(operations);
    let reopened = open(
        &workspace,
        super::super::support::changed_build_parts(&Arc::new(AtomicUsize::new(0))),
        ResourceBounds::default(),
    );
    let rebuilt = reopened
        .produce_native(input, &[], 4)
        .unwrap()
        .continue_value()
        .expect("native production completed");
    assert_eq!(rebuilt.namespace, namespace);
    let after = reopened
        .project()
        .journal()
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot completed");
    let restored = &after.complete_catalog_for_tests().namespaces[&namespace];
    assert_eq!(
        restored.claims().unwrap_or_default(),
        held.claims().unwrap_or_default()
    );
    assert_eq!(restored.read_revision(), held.read_revision());
}

#[test]
fn a_revision_minted_by_a_recompute_is_accepted_by_the_next_direct_session() {
    let workspace = Workspace::new();
    let (operations, input, _namespace) = selected_native(&workspace);
    drop(operations);
    let flipped = workspace.operations_with_clock(
        OperationsConfig::builder().safe_mode(true).build(),
        counting_parts(&Arc::new(AtomicUsize::new(0))),
        Arc::new(SystemClock),
    );
    drop(flipped);
    let recomputing = open(
        &workspace,
        counting_parts(&Arc::new(AtomicUsize::new(0))),
        ResourceBounds::default(),
    );
    let before_recompute = recomputing
        .project()
        .journal()
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot completed")
        .revision();
    assert_eq!(
        recomputing
            .recompute_selected()
            .unwrap()
            .continue_value()
            .expect("recompute completed")
            .len(),
        1
    );
    let minted = recomputing
        .project()
        .journal()
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot completed")
        .revision();
    drop(recomputing);
    let next = open(
        &workspace,
        counting_parts(&Arc::new(AtomicUsize::new(0))),
        ResourceBounds::default(),
    );
    let who = human("reconstruction-test", "alice");
    assert!(
        next.select_native_analysis(input, &[], 4, before_recompute, &who)
            .is_err(),
        "a revision before the recompute is refused"
    );
    next.select_native_analysis(input, &[], 4, minted, &who)
        .unwrap()
        .continue_value()
        .expect("selection completed");
}

#[test]
fn an_entity_removed_from_the_tree_while_closed_excludes_its_selected_namespace_at_open() {
    let workspace = Workspace::new();
    let operations = open(
        &workspace,
        counting_parts(&Arc::new(AtomicUsize::new(0))),
        ResourceBounds::default(),
    );
    let path = workspace.root().join("reconstructed-native.exe");
    std::fs::write(&path, precision_fixtures::import_thunk_image()).unwrap();
    let who = human("reconstruction-test", "alice");
    let input = operations
        .load_input(&path, &who)
        .unwrap()
        .continue_value()
        .expect("input loading completed")
        .image()
        .identity();
    let target = precision_claims::Element::new(
        input,
        precision_binary_model::StageAddress::FileImage(precision_binary_model::FileOffset::new(
            0x210,
        )),
    );
    operations
        .decide_fact(
            target,
            precision_claims::FactValue::NoReturn {
                behavior: precision_claims::ReturnBehavior::DoesNotReturn,
            },
            &who,
        )
        .unwrap()
        .continue_value()
        .expect("fact decision completed");
    let namespace = operations
        .produce_native(input, &[], 4)
        .unwrap()
        .continue_value()
        .expect("native production completed")
        .namespace;
    let before = operations
        .project()
        .journal()
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot completed");
    operations
        .select_native_analysis(input, &[], 4, before.revision(), &who)
        .unwrap()
        .continue_value()
        .expect("selection completed");
    drop(operations);
    std::fs::remove_file(
        workspace
            .root()
            .join(precision_project_format::EntityPath::for_element(target).relative_path()),
    )
    .unwrap();
    let reopened = open(
        &workspace,
        counting_parts(&Arc::new(AtomicUsize::new(0))),
        ResourceBounds::default(),
    );
    let after = reopened
        .project()
        .journal()
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot completed");
    assert_eq!(
        after.complete_catalog_for_tests().namespaces[&namespace]
            .state()
            .clone(),
        NamespaceState::Pending {
            cause: PendingCause::ChangedReads
        },
        "an entity removed while closed excludes the selection that read it"
    );
}
