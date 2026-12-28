use super::super::support::{counting_parts, open};
use crate::support::{Workspace, human, llm};
use precision_binary_model::InputIdentity;
use precision_claims::{EvidenceAddress, NamespaceId};
use precision_journal::{
    FamilyGeneration, JournalError, NamespaceState, PendingCause, RecoveryConfirmation,
};
use precision_operations::{NativeProducerError, OperationError};
use precision_project::ProjectError;
use precision_resource_bounds::ResourceBounds;
use std::sync::{Arc, Barrier, atomic::AtomicUsize};

#[test]
fn explicit_selection_and_deselection_change_current_support_without_erasing_evidence() {
    let workspace = Workspace::new();
    let operations = open(
        &workspace,
        counting_parts(&Arc::new(AtomicUsize::new(0))),
        ResourceBounds::default(),
    );
    let path = workspace.root().join("selected-native.exe");
    std::fs::write(&path, precision_fixtures::import_thunk_image()).unwrap();
    let input = operations
        .load_input(&path, &human("native-test", "alice"))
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
    let before = operations
        .project()
        .journal()
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot must complete");
    assert_eq!(before.current_claims(), [] as [precision_claims::Claim; 0]);
    let who = human("selection-test", "alice");
    operations
        .select_native_analysis(input, &[], 4, before.revision(), &who)
        .unwrap()
        .continue_value()
        .expect("native selection must complete");
    // The complete read: the whole namespace entry is compared below.
    let selected = operations
        .project()
        .journal()
        .complete_analysis_status_for_tests()
        .unwrap()
        .continue_value()
        .expect("analysis status must complete")
        .arbitration;
    let original = selected.complete_catalog_for_tests().namespaces[&produced.namespace].clone();
    assert_eq!(
        selected.current_claims(),
        original.claims().unwrap_or_default()
    );
    assert_eq!(selected.manifest().selected_analysis().len(), 1);
    assert_eq!(
        selected.manifest().selected_analysis()[0].selected_by,
        operations.tracking_level().project(&who)
    );
    let identity = selected.manifest().selected_analysis()[0].clone();
    operations
        .select_native_analysis(
            input,
            &[],
            4,
            selected.revision(),
            &human("selection-test", "bob"),
        )
        .unwrap()
        .continue_value()
        .expect("native selection must complete");
    let repeated = operations
        .project()
        .journal()
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot must complete");
    assert_eq!(repeated.revision(), selected.revision());
    assert_eq!(repeated.manifest().selected_analysis(), &[identity]);
    operations
        .deselect_analysis(produced.namespace, repeated.revision(), &who)
        .unwrap()
        .continue_value()
        .expect("native deselection must complete");
    let after = operations
        .project()
        .journal()
        .complete_analysis_status_for_tests()
        .unwrap()
        .continue_value()
        .expect("analysis status must complete")
        .arbitration;
    assert_eq!(after.current_claims(), [] as [precision_claims::Claim; 0]);
    assert_eq!(
        after.complete_catalog_for_tests().namespaces[&produced.namespace],
        original
    );
    assert_eq!(
        after
            .retained_claims()
            .unwrap()
            .continue_value()
            .expect("retained claims must complete"),
        original.claims().unwrap_or_default()
    );
    assert_eq!(after.manifest().selected_analysis(), []);
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "one scenario walked step by step, its order being what it checks"
)]
fn nonhuman_and_stale_view_selections_never_lose_the_admitted_human_configuration() {
    let workspace = Workspace::new();
    let operations = open(
        &workspace,
        counting_parts(&Arc::new(AtomicUsize::new(0))),
        ResourceBounds::default(),
    );
    let (path, input) = workspace.write_image("selection-refusals.exe");
    operations
        .load_input(&path, &human("native-test", "alice"))
        .unwrap()
        .continue_value()
        .expect("input loading must complete");
    let before = operations
        .project()
        .journal()
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot must complete");
    let origin = llm("selection-test", "assistant", "fixture-model");
    assert!(matches!(
        operations.select_native_analysis(input, &[], 4, before.revision(), &origin),
        Err(OperationError::NativeProducer(
            NativeProducerError::HumanSelectionRequired
        ))
    ));
    assert_eq!(
        operations
            .project()
            .journal()
            .arbitration_snapshot()
            .unwrap()
            .continue_value()
            .expect("snapshot must complete")
            .revision(),
        before.revision()
    );
    let alice = human("selection-test", "alice");
    operations
        .select_native_analysis(input, &[], 4, before.revision(), &alice)
        .unwrap()
        .continue_value()
        .expect("native selection must complete");
    let current = operations
        .project()
        .journal()
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot must complete");
    let failure = operations
        .select_native_analysis(
            input,
            &[],
            5,
            before.revision(),
            &human("selection-test", "bob"),
        )
        .unwrap_err();
    let OperationError::Project(project_failure) = failure else {
        panic!("expected a project view conflict, got {failure:?}");
    };
    assert!(
        matches!(project_failure.as_ref(), ProjectError::Journal(JournalError::AnalysisViewChanged(source))
        if source.expected == before.revision() && source.actual == current.revision())
    );
    assert_eq!(
        operations
            .project()
            .journal()
            .arbitration_snapshot()
            .unwrap()
            .continue_value()
            .expect("snapshot must complete")
            .manifest()
            .selected_analysis(),
        current.manifest().selected_analysis()
    );
    assert!(matches!(
        operations.deselect_analysis(
            current.manifest().selected_analysis()[0].namespace,
            current.revision(),
            &origin
        ),
        Err(OperationError::NativeProducer(
            NativeProducerError::HumanSelectionRequired
        ))
    ));
    operations
        .select_native_analysis(
            input,
            &[],
            5,
            current.revision(),
            &human("selection-test", "bob"),
        )
        .unwrap()
        .continue_value()
        .expect("native selection must complete");
    assert_eq!(
        operations
            .project()
            .manifest()
            .unwrap()
            .selected_analysis()
            .len(),
        2
    );
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "one scenario walked step by step, its order being what it checks"
)]
fn simultaneous_selections_admit_one_view_and_preserve_both_on_explicit_retry() {
    let workspace = Workspace::new();
    let operations = open(
        &workspace,
        counting_parts(&Arc::new(AtomicUsize::new(0))),
        ResourceBounds::default(),
    );
    let (path, input) = workspace.write_image("concurrent-selections.exe");
    operations
        .load_input(&path, &human("native-test", "alice"))
        .unwrap()
        .continue_value()
        .expect("input loading must complete");
    let before = operations
        .project()
        .journal()
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot must complete");
    let barrier = Barrier::new(2);
    let outcomes = std::thread::scope(|threads| {
        let first = threads.spawn(|| {
            barrier.wait();
            operations.select_native_analysis(
                input,
                &[],
                4,
                before.revision(),
                &human("selection-test", "alice"),
            )
        });
        let second = threads.spawn(|| {
            barrier.wait();
            operations.select_native_analysis(
                input,
                &[],
                5,
                before.revision(),
                &human("selection-test", "bob"),
            )
        });
        [
            (4, "alice", first.join().unwrap()),
            (5, "bob", second.join().unwrap()),
        ]
    });
    let current = operations
        .project()
        .journal()
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot must complete");
    assert_eq!(current.sequence(), before.sequence().next().unwrap());
    assert_eq!(current.manifest().selected_analysis().len(), 1);
    let admitted = current.manifest().selected_analysis()[0].clone();
    let mut published = 0;
    let mut refused = None;
    for (minimum, actor, outcome) in outcomes {
        match outcome {
            Ok(std::ops::ControlFlow::Continue(receipt)) => {
                published += 1;
                assert_eq!(receipt.sequence(), current.sequence());
                assert_eq!(admitted.request.minimum_string_characters, minimum);
                assert_eq!(
                    admitted.selected_by,
                    operations
                        .tracking_level()
                        .project(&human("selection-test", actor))
                );
            }
            Err(OperationError::Project(source)) => {
                assert!(
                    matches!(source.as_ref(), ProjectError::Journal(JournalError::AnalysisViewChanged(conflict))
                    if conflict.expected == before.revision() && conflict.actual == current.revision())
                );
                refused = Some((minimum, actor));
            }
            Err(failure) => panic!("expected a changed view, got {failure:?}"),
            Ok(std::ops::ControlFlow::Break(())) => panic!("native selection stopped"),
        }
    }
    assert_eq!(published, 1);
    let (minimum, actor) = refused.unwrap();
    operations
        .select_native_analysis(
            input,
            &[],
            minimum,
            current.revision(),
            &human("selection-test", actor),
        )
        .unwrap()
        .continue_value()
        .expect("native selection must complete");
    let after = operations
        .project()
        .journal()
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot must complete");
    assert_eq!(after.manifest().selected_analysis().len(), 2);
    assert!(after.manifest().selected_analysis().contains(&admitted));
}

#[test]
fn a_nonhuman_confirmation_of_drift_is_refused_before_any_change() {
    let workspace = Workspace::new();
    let operations = open(
        &workspace,
        counting_parts(&Arc::new(AtomicUsize::new(0))),
        ResourceBounds::default(),
    );
    let before = operations
        .project()
        .journal()
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot must complete");
    let namespace = NamespaceId::new(InputIdentity::of_content(b"no-drift-namespace"));
    let origin = llm("selection-test", "assistant", "fixture-model");
    assert!(matches!(
        operations.confirm_drifted_analysis(namespace, before.revision(), &origin),
        Err(OperationError::NativeProducer(
            NativeProducerError::HumanSelectionRequired
        ))
    ));
    assert_eq!(
        operations
            .project()
            .journal()
            .arbitration_snapshot()
            .unwrap()
            .continue_value()
            .expect("snapshot must complete")
            .revision(),
        before.revision()
    );
}

#[test]
fn a_nonhuman_confirmation_of_recovery_is_refused_before_any_change() {
    let workspace = Workspace::new();
    let operations = open(
        &workspace,
        counting_parts(&Arc::new(AtomicUsize::new(0))),
        ResourceBounds::default(),
    );
    let before = operations
        .project()
        .journal()
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot must complete");
    let confirmation = RecoveryConfirmation::builder()
        .namespace(NamespaceId::new(InputIdentity::of_content(b"no-candidate")))
        .candidate(InputIdentity::of_content(b"no-candidate-digest"))
        .evidence(EvidenceAddress::new(InputIdentity::of_content(
            b"no-candidate-evidence",
        )))
        .build();
    let origin = llm("selection-test", "assistant", "fixture-model");
    assert!(matches!(
        operations.confirm_recovered_analysis(confirmation, before.revision(), &origin),
        Err(OperationError::NativeProducer(
            NativeProducerError::HumanSelectionRequired
        ))
    ));
    assert_eq!(
        operations
            .project()
            .journal()
            .arbitration_snapshot()
            .unwrap()
            .continue_value()
            .expect("snapshot must complete")
            .revision(),
        before.revision()
    );
}

#[test]
fn a_candidate_without_a_baseline_becomes_current_support_only_by_a_bound_human_confirmation() {
    let workspace = Workspace::new();
    let operations = open(
        &workspace,
        counting_parts(&Arc::new(AtomicUsize::new(0))),
        ResourceBounds::default(),
    );
    let path = workspace.root().join("recovered-native.exe");
    std::fs::write(&path, precision_fixtures::import_thunk_image()).unwrap();
    let who = human("selection-test", "alice");
    let input = operations
        .load_input(&path, &who)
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
    let journal = operations.project().journal();
    let snapshot = journal
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot must complete");
    operations
        .select_native_analysis(input, &[], 4, snapshot.revision(), &who)
        .unwrap()
        .continue_value()
        .expect("native selection must complete");
    journal
        .advance_family_generation(
            journal
                .analysis_summary()
                .unwrap()
                .continue_value()
                .expect("analysis summary must complete")
                .revision,
            &[FamilyGeneration::FIRST],
        )
        .unwrap()
        .continue_value()
        .expect("generation advance must complete");
    operations
        .produce_native(input, &[], 4)
        .unwrap()
        .continue_value()
        .expect("native production must complete");
    let held = journal
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot must complete");
    let Some(NamespaceState::Pending {
        cause:
            PendingCause::BaselineUnavailable {
                candidate,
                evidence,
            },
    }) = held.namespace_state(produced.namespace).cloned()
    else {
        panic!("the output published without a baseline must be a candidate");
    };
    assert_eq!(held.current_claims(), [] as [precision_claims::Claim; 0]);
    let bound = |candidate, evidence| {
        RecoveryConfirmation::builder()
            .namespace(produced.namespace)
            .candidate(candidate)
            .evidence(evidence)
            .build()
    };
    let other = InputIdentity::of_content(b"another candidate");
    assert!(
        operations
            .confirm_recovered_analysis(bound(other, evidence), held.revision(), &who)
            .is_err(),
        "a confirmation bound to another candidate is refused"
    );
    operations
        .confirm_recovered_analysis(bound(candidate, evidence), held.revision(), &who)
        .unwrap()
        .continue_value()
        .expect("recovery confirmation must complete");
    let confirmed = journal
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot must complete");
    assert_eq!(
        confirmed.namespace_state(produced.namespace),
        Some(&NamespaceState::Current)
    );
    assert_ne!(
        confirmed.current_claims(),
        [] as [precision_claims::Claim; 0],
        "the confirmed output supplies current support"
    );
}
