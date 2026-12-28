//! Changes made to the tree while the project was closed, such as a `git checkout`, imported when it opens.

use std::error::Error;
use std::fs;

use precision_claims::SourceClass;
use precision_journal::{AppendOutcome, OperationKind, Sequence};
use precision_project::{CheckpointReason, OpenOptions};
use precision_project_format::{
    EntityFile, EntityFileError, ProjectFile, ProjectManifest, ReadError, RecordError,
    RejectionReason,
};
use precision_resource_bounds::{ResourceBound, ResourceBoundError, ResourceBounds};

use crate::common::{
    Workspace, analyse, append_claim, attribution, element, heuristics_first, input, name_claim,
    name_claim_for, primary_name_of,
};

#[test]
fn a_file_edited_while_the_project_was_closed_is_imported_as_an_entry_of_the_external_client() {
    let workspace = Workspace::new();
    let (project, _) = workspace.open();
    let who = attribution("cli", "operator");
    analyse(&project, &who);
    append_claim(
        &project,
        &name_claim(0x1000, "original", SourceClass::DebugInformation),
        &who,
    );
    project
        .checkpoint(CheckpointReason::ExplicitSave)
        .unwrap()
        .into_recorded()
        .unwrap();
    drop(project);
    let outside = EntityFile::builder()
        .element(element(0x1000))
        .claims([name_claim(
            0x1000,
            "edited outside",
            SourceClass::HumanDecision,
        )])
        .build()
        .unwrap();
    fs::write(workspace.file_of(0x1000), outside.to_bytes().unwrap()).unwrap();

    let (project, report) = workspace.open();

    assert_eq!(
        report.import(),
        AppendOutcome::Committed {
            sequence: Sequence::new(3)
        }
    );
    let entry = project.journal().entry(Sequence::new(3)).unwrap().unwrap();
    assert_eq!(entry.operation(), OperationKind::ExternalImport);
    assert_eq!(entry.attribution().client().as_str(), "vcs-external");
    assert_eq!(
        primary_name_of(&project, element(0x1000)).as_deref(),
        Some("edited outside")
    );
}

#[test]
fn the_imported_change_is_committed_by_the_next_checkpoint_under_the_external_client() {
    let workspace = Workspace::new();
    let (project, _) = workspace.open();
    append_claim(
        &project,
        &name_claim(0x1000, "original", SourceClass::HumanDecision),
        &attribution("cli", "operator"),
    );
    project
        .checkpoint(CheckpointReason::ExplicitSave)
        .unwrap()
        .into_recorded()
        .unwrap();
    drop(project);
    let outside = EntityFile::builder()
        .element(element(0x1000))
        .claims([name_claim(
            0x1000,
            "edited outside",
            SourceClass::DebugInformation,
        )])
        .build()
        .unwrap();
    fs::write(workspace.file_of(0x1000), outside.to_bytes().unwrap()).unwrap();
    let (project, _) = workspace.open();
    assert_eq!(
        workspace
            .git_output(&["status", "--porcelain"])
            .lines()
            .count(),
        1
    );

    project
        .checkpoint(CheckpointReason::ExplicitSave)
        .unwrap()
        .into_recorded()
        .unwrap();

    assert!(
        workspace
            .trailers_of_last_commit()
            .contains(&"Precision-Client: vcs-external".to_owned())
    );
    workspace.assert_sound_and_clean();
}

#[test]
fn a_git_checkout_of_an_older_state_is_imported_like_any_other_outside_change() {
    let workspace = Workspace::new();
    let (project, _) = workspace.open();
    let who = attribution("cli", "operator");
    analyse(&project, &who);
    append_claim(
        &project,
        &name_claim(0x1000, "first", SourceClass::HumanDecision),
        &who,
    );
    project
        .checkpoint(CheckpointReason::ExplicitSave)
        .unwrap()
        .into_recorded()
        .unwrap();
    let first_commit = workspace
        .git_output(&["rev-parse", "HEAD"])
        .trim()
        .to_owned();
    append_claim(
        &project,
        &name_claim(0x2000, "second", SourceClass::HumanDecision),
        &who,
    );
    project
        .checkpoint(CheckpointReason::ExplicitSave)
        .unwrap()
        .into_recorded()
        .unwrap();
    drop(project);
    workspace.git_output(&["checkout", "-q", &first_commit, "--", "precision"]);
    fs::remove_file(workspace.file_of(0x2000)).ok();

    let (project, report) = workspace.open();

    assert!(matches!(report.import(), AppendOutcome::Committed { .. }));
    assert_eq!(
        primary_name_of(&project, element(0x1000)).as_deref(),
        Some("first")
    );
    assert_eq!(primary_name_of(&project, element(0x2000)), None);
}

#[test]
fn a_malformed_file_is_reported_while_the_other_files_import() {
    let workspace = Workspace::new();
    let (project, _) = workspace.open();
    let who = attribution("cli", "operator");
    analyse(&project, &who);
    append_claim(
        &project,
        &name_claim(0x1000, "kept", SourceClass::HumanDecision),
        &who,
    );
    drop(project);
    fs::write(workspace.file_of(0x1000), "hand-edited garbage\n").unwrap();
    let good = EntityFile::builder()
        .element(element(0x2000))
        .claims([name_claim(0x2000, "added", SourceClass::HumanDecision)])
        .build()
        .unwrap();
    fs::create_dir_all(workspace.file_of(0x2000).parent().unwrap()).unwrap();
    fs::write(workspace.file_of(0x2000), good.to_bytes().unwrap()).unwrap();

    let (project, report) = workspace.open();

    let [rejected] = report.rejected() else {
        panic!("one rejected file expected");
    };
    assert!(
        rejected.path().ends_with("1000.jsonl"),
        "{}",
        rejected.path()
    );
    let RejectionReason::Content(EntityFileError::Record { line, .. }) = rejected.reason() else {
        panic!("malformed content must retain its typed record refusal");
    };
    assert_eq!(*line, 1);
    let reason = rejected
        .source()
        .unwrap()
        .downcast_ref::<RejectionReason>()
        .unwrap();
    let entity = reason
        .source()
        .unwrap()
        .downcast_ref::<EntityFileError>()
        .unwrap();
    let record = entity
        .source()
        .unwrap()
        .downcast_ref::<RecordError>()
        .unwrap();
    assert!(matches!(record, RecordError::Malformed(_)));
    assert!(record.source().is_some());
    assert_eq!(rejected.to_string(), reason.to_string());
    let retained = report.clone();
    assert!(std::ptr::eq(
        retained.rejected()[0].reason(),
        rejected.reason()
    ));
    assert_eq!(
        primary_name_of(&project, element(0x1000)).as_deref(),
        Some("kept")
    );
    assert_eq!(
        primary_name_of(&project, element(0x2000)).as_deref(),
        Some("added")
    );
}

#[test]
fn an_oversized_file_retains_its_exact_resource_cause_while_a_sibling_imports() {
    let workspace = Workspace::new();
    let (project, _) = workspace.open();
    analyse(&project, &attribution("cli", "operator"));
    drop(project);
    let good = EntityFile::builder()
        .element(element(0x2000))
        .claims([name_claim(0x2000, "added", SourceClass::HumanDecision)])
        .build()
        .unwrap();
    let good_bytes = good.to_bytes().unwrap();
    let manifest_bytes = fs::read(workspace.root().join("precision/project.json")).unwrap();
    let limit = u64::try_from(good_bytes.len().max(manifest_bytes.len())).unwrap();
    let attempted = limit + 1;
    fs::create_dir_all(workspace.file_of(0x1000).parent().unwrap()).unwrap();
    fs::write(
        workspace.file_of(0x1000),
        vec![b'x'; usize::try_from(attempted).unwrap()],
    )
    .unwrap();
    fs::write(workspace.file_of(0x2000), &good_bytes).unwrap();
    let bounds = ResourceBounds::builder()
        .project_file_size_bytes(limit)
        .build();
    let (project, report) = Workspace::expect_opened(
        workspace
            .try_open(OpenOptions::builder().bounds(bounds).build())
            .unwrap(),
    );
    let [rejected] = report.rejected() else {
        panic!("only the oversized file must be refused");
    };
    assert!(rejected.path().ends_with("1000.jsonl"));
    let RejectionReason::Read(ReadError::Bound(cause)) = rejected.reason() else {
        panic!("the public report must retain the read resource refusal");
    };
    assert_eq!(
        *cause,
        ResourceBoundError::LimitReached {
            bound: ResourceBound::ProjectFileSize,
            limit,
            attempted
        }
    );
    let reason = rejected
        .source()
        .unwrap()
        .downcast_ref::<RejectionReason>()
        .unwrap();
    let read = reason
        .source()
        .unwrap()
        .downcast_ref::<ReadError>()
        .unwrap();
    assert_eq!(
        read.source()
            .unwrap()
            .downcast_ref::<ResourceBoundError>()
            .unwrap(),
        cause
    );
    assert_eq!(
        primary_name_of(&project, element(0x2000)).as_deref(),
        Some("added")
    );
}

#[test]
fn a_tree_in_line_with_the_journal_imports_nothing() {
    let workspace = Workspace::new();
    let (project, _) = workspace.open();
    append_claim(
        &project,
        &name_claim(0x1000, "a", SourceClass::HumanDecision),
        &attribution("cli", "operator"),
    );
    drop(project);

    let (_project, report) = workspace.open();

    assert_eq!(report.import(), AppendOutcome::Unchanged);
}

#[test]
fn a_manifest_changed_while_the_project_was_closed_is_imported_with_the_files() {
    let workspace = Workspace::new();
    drop(workspace.open());
    let outside = ProjectManifest::builder()
        .inputs(vec![input()])
        .policy(heuristics_first())
        .build();
    fs::write(
        workspace.root().join(ProjectFile::manifest_path()),
        outside.to_bytes().unwrap(),
    )
    .unwrap();

    let (project, report) = workspace.open();

    assert_eq!(
        report.import(),
        AppendOutcome::Committed {
            sequence: Sequence::new(1)
        }
    );
    let entry = project.journal().entry(Sequence::new(1)).unwrap().unwrap();
    assert_eq!(entry.operation(), OperationKind::ExternalImport);
    assert_eq!(entry.attribution().client().as_str(), "vcs-external");
    assert_eq!(entry.manifest().unwrap().after(), &outside);
    assert_eq!(project.manifest().unwrap(), outside);
}

#[test]
fn external_type_edits_and_deletions_reconcile_without_an_input() {
    let workspace = Workspace::new();
    let (project, _) = workspace.open();
    let who = attribution("cli", "operator");
    let subject = precision_claims::Element::Type {
        type_id: "ab".repeat(32).parse().unwrap(),
    };
    append_claim(
        &project,
        &name_claim_for(subject, "Node", SourceClass::HumanDecision),
        &who,
    );
    project
        .checkpoint_all(CheckpointReason::ExplicitSave)
        .unwrap();
    drop(project);
    let outside = EntityFile::builder()
        .element(subject)
        .claims([name_claim_for(
            subject,
            "EditedNode",
            SourceClass::HumanDecision,
        )])
        .build()
        .unwrap();
    fs::write(
        workspace.file_of_element(subject),
        outside.to_bytes().unwrap(),
    )
    .unwrap();
    let (project, report) = workspace.open();
    assert!(matches!(report.import(), AppendOutcome::Committed { .. }));
    assert_eq!(
        primary_name_of(&project, subject).as_deref(),
        Some("EditedNode")
    );
    assert_eq!(project.manifest().unwrap().inputs(), []);
    let entry = project
        .journal()
        .entry(project.journal().last_sequence().unwrap())
        .unwrap()
        .unwrap();
    assert_eq!(entry.operation(), OperationKind::ExternalImport);
    assert_eq!(entry.attribution().client().as_str(), "vcs-external");
    project
        .checkpoint_all(CheckpointReason::ExplicitSave)
        .unwrap();
    workspace.assert_sound_and_clean();
    drop(project);
    fs::remove_file(workspace.file_of_element(subject)).unwrap();
    let (project, report) = workspace.open();
    assert!(matches!(report.import(), AppendOutcome::Committed { .. }));
    assert_eq!(primary_name_of(&project, subject), None);
    project
        .checkpoint_all(CheckpointReason::ExplicitSave)
        .unwrap();
    workspace.assert_sound_and_clean();
}
