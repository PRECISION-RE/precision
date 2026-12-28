//! Opening a project: the single-writer outcome, the manifest and the policy.

use std::fs;

use precision_claims::{
    Combiner, EffectiveValue, FactKind, KindPolicy, Policy, PrimaryName, RankEntry, SourceClass,
};
use precision_project::{CheckpointRecovery, OpenOptions, OpenOutcome, ProjectError};
use precision_project_format::TreeError;
use precision_version_control::DisabledVersionControl;

use crate::common::{
    TestProject, Workspace, analyse, append_claim, attribution, element, expect_completed,
    name_claim, options, with_opening_memory,
};

#[test]
fn prior_typed_stop_prevents_opening_effects() {
    let workspace = Workspace::new();
    let connector = workspace.connector();
    let bounds = precision_resource_bounds::ResourceBounds::default();
    let memory = precision_resource_bounds::ScopedMemory::new(&bounds);
    let stopped = precision_wire_model::with_typed_failure_scope(|capture| {
        assert_eq!(capture.capture(), Ok(true));
        assert!(matches!(
            TestProject::open(workspace.root(), connector, options(), &memory, &|| Ok(())),
            Ok(std::ops::ControlFlow::Break(()))
        ));
        Err::<(), _>(std::io::Error::from(std::io::ErrorKind::Interrupted))
    });
    assert!(
        matches!(stopped, Err(precision_wire_model::TypedFailureBoundaryError::Operation(source)) if source.kind() == std::io::ErrorKind::Interrupted)
    );
    assert!(!workspace.root().join("precision/project.json").exists());
    assert!(!workspace.root().join(".precision/state.redb").exists());
}

#[test]
fn checkpoint_typed_stop_prevents_opening_effects() {
    let workspace = Workspace::new();
    let connector = workspace.connector();
    let bounds = precision_resource_bounds::ResourceBounds::default();
    let memory = precision_resource_bounds::ScopedMemory::new(&bounds);
    let stopped = precision_wire_model::with_typed_failure_scope(|capture| {
        let opened = TestProject::open(workspace.root(), connector, options(), &memory, &|| {
            assert_eq!(capture.capture(), Ok(true));
            Ok(())
        });
        assert!(matches!(opened, Ok(std::ops::ControlFlow::Break(()))));
        Err::<(), _>(std::io::Error::from(std::io::ErrorKind::Interrupted))
    });
    assert!(
        matches!(stopped, Err(precision_wire_model::TypedFailureBoundaryError::Operation(source))
        if source.kind() == std::io::ErrorKind::Interrupted)
    );
    assert!(!workspace.root().join("precision/project.json").exists());
    assert!(!workspace.root().join(".precision/state.redb").exists());
}

#[test]
fn a_new_directory_becomes_a_project_with_a_manifest_and_a_store() {
    let workspace = Workspace::new();

    let (project, report) = workspace.open();

    assert!(report.created());
    assert_eq!(report.checkpoint(), &CheckpointRecovery::NothingPending);
    assert!(report.rejected().is_empty());
    assert!(workspace.root().join("precision/project.json").is_file());
    assert!(workspace.root().join(".precision/state.redb").is_file());
    assert_eq!(project.manifest().unwrap().policy(), &Policy::default());
}

#[test]
fn a_project_opens_again_with_what_it_held() {
    let workspace = Workspace::new();
    let (project, _) = workspace.open();
    append_claim(
        &project,
        &name_claim(0x1000, "main", SourceClass::HumanDecision),
        &attribution("cli", "operator"),
    );
    drop(project);

    let (reopened, report) = workspace.open();

    assert!(!report.created());
    assert_eq!(reopened.journal().entities().unwrap().len(), 1);
}

#[test]
fn a_directory_that_is_not_a_project_is_refused_unless_creation_is_asked_for() {
    let workspace = Workspace::new();
    let options = OpenOptions::builder().build();

    let error = workspace.try_open(options).unwrap_err();

    assert!(matches!(error, ProjectError::NotAProject { .. }));
    assert!(!workspace.root().join("precision/project.json").exists());
}

#[test]
fn a_second_open_while_the_project_is_held_is_the_typed_already_open_outcome() {
    let workspace = Workspace::new();
    let (first, _) = workspace.open();

    let second = workspace.try_open(options()).unwrap();

    assert!(matches!(
        second,
        std::ops::ControlFlow::Continue(OpenOutcome::AlreadyOpen)
    ));
    drop(first);
    let (reopened, _) = workspace.open();
    drop(reopened);
}

#[test]
fn a_malformed_manifest_is_refused_naming_the_manifest() {
    let workspace = Workspace::new();
    drop(workspace.open());
    fs::write(
        workspace.root().join("precision/project.json"),
        "not a manifest\n",
    )
    .unwrap();

    let error = workspace.try_open(options()).unwrap_err();

    assert!(matches!(
        error,
        ProjectError::Tree(TreeError::Manifest { .. })
    ));
}

#[test]
fn a_manifest_of_a_newer_format_is_refused() {
    let workspace = Workspace::new();
    drop(workspace.open());
    fs::write(
        workspace.root().join("precision/project.json"),
        "{\"format\":\"999.0.0\"}\n",
    )
    .unwrap();

    let error = workspace.try_open(options()).unwrap_err();

    assert!(matches!(
        error,
        ProjectError::Tree(TreeError::Manifest { .. })
    ));
}

#[test]
fn the_effective_names_follow_the_policy_of_the_manifest() {
    let workspace = Workspace::new();
    let (project, _) = workspace.open();
    let who = attribution("cli", "operator");
    analyse(&project, &who);
    append_claim(
        &project,
        &name_claim(0x1000, "from_debug", SourceClass::DebugInformation),
        &who,
    );
    append_claim(
        &project,
        &name_claim(0x1000, "guessed", SourceClass::AnalysisHeuristic),
        &who,
    );
    append_claim(
        &project,
        &name_claim(0x1000, "from_signature", SourceClass::LibrarySignature),
        &who,
    );
    let snapshot = expect_completed(project.journal().arbitration_snapshot().unwrap());
    assert_eq!(
        expect_completed(snapshot.retained_claims().unwrap()).len(),
        3
    );
    assert!(
        snapshot
            .current_claims()
            .iter()
            .all(|claim| { claim.content().source() != SourceClass::AnalysisHeuristic })
    );

    let resolution = expect_completed(project.resolution().unwrap());
    let fact = resolution
        .fact(
            &precision_claims::FactKey::builder()
                .element(element(0x1000))
                .kind(FactKind::Name)
                .build(),
        )
        .unwrap();
    let EffectiveValue::Name {
        primary: PrimaryName::Resolved { name },
        ..
    } = fact.value()
    else {
        panic!("a resolved name expected");
    };
    assert_eq!(name.name().as_str(), "from_debug");
    assert_eq!(resolution.conflicts().len(), 1);

    let signatures_first = Policy::builder()
        .names(
            KindPolicy::builder()
                .combiner(Combiner::PrimaryWithAliases)
                .ranking(vec![
                    RankEntry::any(SourceClass::AnalysisHeuristic),
                    RankEntry::any(SourceClass::LibrarySignature),
                    RankEntry::any(SourceClass::DebugInformation),
                ])
                .build(),
        )
        .comments(Policy::default().base(FactKind::Comment).clone())
        .build()
        .unwrap();
    expect_completed(project.set_policy(signatures_first.clone(), who).unwrap());
    let after = expect_completed(project.resolution().unwrap());
    let fact = after
        .fact(
            &precision_claims::FactKey::builder()
                .element(element(0x1000))
                .kind(FactKind::Name)
                .build(),
        )
        .unwrap();
    let EffectiveValue::Name {
        primary: PrimaryName::Resolved { name },
        ..
    } = fact.value()
    else {
        panic!("a resolved name expected");
    };
    assert_eq!(name.name().as_str(), "from_signature");

    drop(project);
    let (reopened, _) = workspace.open();
    assert_eq!(reopened.manifest().unwrap().policy(), &signatures_first);
}

#[test]
fn a_project_without_version_control_still_keeps_its_journal_and_tree() {
    let workspace = Workspace::new();
    let outcome = expect_completed(
        with_opening_memory(options(), |options, memory| {
            precision_project::Project::<precision_store_redb::RedbStore, _>::open(
                workspace.root(),
                DisabledVersionControl,
                options,
                memory,
                &|| Ok(()),
            )
        })
        .unwrap(),
    );
    let OpenOutcome::Opened { project, .. } = outcome else {
        panic!("the project must open");
    };

    expect_completed(
        project
            .append(
                attribution("cli", "operator"),
                vec![crate::common::assert_edit(&name_claim(
                    0x1000,
                    "main",
                    SourceClass::HumanDecision,
                ))],
            )
            .unwrap(),
    );

    assert!(workspace.file_of(0x1000).is_file());
    assert_eq!(project.checkpoint_due().unwrap(), None);
    let recorded = project
        .checkpoint_all(precision_project::CheckpointReason::ExplicitSave)
        .unwrap()
        .into_recorded();
    assert_eq!(recorded.len(), 0);
}
