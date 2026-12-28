//! The status of the project and its checkpoint, checked by git itself.

use std::process::Command;

use precision_attribution::TrackingLevel;
use precision_operations::OperationsConfig;

use crate::support::{Workspace, code_address, element, human};

fn git(workspace: &Workspace, arguments: &[&str]) -> String {
    let output = Command::new("git")
        .args(arguments)
        .current_dir(workspace.root())
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .output()
        .expect("the git executable must be available as the test oracle");
    assert!(
        output.status.success(),
        "git {arguments:?} failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap()
}

#[test]
fn a_new_project_has_an_empty_status() {
    let workspace = Workspace::new();
    let operations = workspace.operations_with(
        OperationsConfig::builder()
            .tracking_level(TrackingLevel::Reduced)
            .build(),
    );

    let status = operations.status().unwrap();

    assert_eq!(status.tracking_level(), TrackingLevel::Reduced);
    assert!(status.versioning_enabled());
    assert_eq!(status.journal_sequence(), None);
    assert_eq!(status.branch_tip(), None);
    assert!(!status.checkpoint_pending());
    assert_eq!(status.inputs().len(), 0);
}

#[test]
fn changes_wait_for_a_checkpoint_which_then_moves_the_branch_and_leaves_git_sound() {
    let workspace = Workspace::new();
    let operations = workspace.operations();
    let (path, identity) = workspace.write_image("small.exe");
    operations
        .load_input(&path, &human("cli", "alice"))
        .unwrap()
        .continue_value()
        .expect("input loading completed");
    operations
        .rename_function(
            element(identity, code_address()),
            "entry",
            &human("cli", "alice"),
        )
        .unwrap()
        .continue_value()
        .expect("rename completed");
    assert!(operations.status().unwrap().checkpoint_pending());

    let checkpoint = operations
        .checkpoint()
        .unwrap()
        .into_recorded()
        .pop()
        .expect("changes were waiting");

    let status = operations.status().unwrap();
    assert_eq!(status.branch_tip(), Some(checkpoint.commit()));
    assert!(!status.checkpoint_pending());
    assert_eq!(
        status
            .journal_sequence()
            .map(precision_journal::Sequence::get),
        Some(2)
    );
    git(&workspace, &["fsck", "--full", "--strict"]);
    // The small image sits in the project directory, untracked by design of the test; the project tree is clean.
    let porcelain = git(&workspace, &["status", "--porcelain", "--", "precision"]);
    assert_eq!(porcelain, "");
    assert!(git(&workspace, &["log", "-1", "--format=%B"]).contains("Precision-"));
}

#[test]
fn a_checkpoint_with_nothing_waiting_makes_no_commit() {
    let workspace = Workspace::new();
    let operations = workspace.operations();

    assert_eq!(operations.checkpoint().unwrap().into_recorded().pop(), None);
}

#[test]
fn ending_the_session_commits_every_run_of_changes_under_its_own_attribution() {
    let workspace = Workspace::new();
    let operations = workspace.operations();
    let (path, identity) = workspace.write_image("small.exe");
    operations
        .load_input(&path, &human("cli", "alice"))
        .unwrap()
        .continue_value()
        .expect("input loading completed");
    operations
        .rename_function(
            element(identity, code_address()),
            "entry",
            &human("mcp", "bob"),
        )
        .unwrap()
        .continue_value()
        .expect("rename completed");

    let commits = operations.end_session().unwrap().into_recorded();

    assert_eq!(commits.len(), 2);
    assert!(!operations.status().unwrap().checkpoint_pending());
    git(&workspace, &["fsck", "--full", "--strict"]);
}

#[test]
fn a_checkpoint_is_due_when_the_attribution_changes_and_not_while_the_same_author_works() {
    let workspace = Workspace::new();
    let operations = workspace.operations();
    let (path, identity) = workspace.write_image("small.exe");
    operations
        .load_input(&path, &human("cli", "alice"))
        .unwrap()
        .continue_value()
        .expect("input loading completed");
    assert_eq!(
        operations.checkpoint_if_due().unwrap().into_recorded(),
        None
    );

    operations
        .rename_function(
            element(identity, code_address()),
            "entry",
            &human("mcp", "bob"),
        )
        .unwrap()
        .continue_value()
        .expect("rename completed");
    let due = operations.checkpoint_if_due().unwrap().into_recorded();

    assert!(due.is_some(), "the earlier run of another author is due");
    assert_eq!(
        operations.checkpoint_if_due().unwrap().into_recorded(),
        None
    );
}
