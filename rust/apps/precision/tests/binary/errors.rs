//! What the binary says when it fails: the cause that failed, with its chain, and nothing else.

use std::fs;

use crate::support::{BinaryProject, stderr};

#[test]
fn a_repository_that_cannot_be_opened_is_reported_with_its_cause_and_not_as_a_missing_project() {
    let directory = tempfile::tempdir().unwrap();
    fs::write(directory.path().join(".git"), "this is not a repository").unwrap();

    let output = std::process::Command::new(env!("CARGO_BIN_EXE_precision"))
        .arg("--project")
        .arg(directory.path())
        .arg("status")
        .output()
        .unwrap();

    assert!(!output.status.success());
    let message = stderr(&output);
    assert!(message.contains("version control failed"), "{message}");
    assert!(message.contains("caused by"), "{message}");
    assert!(!message.contains("is not a Precision project"), "{message}");
}

#[test]
fn a_client_with_no_daemon_does_not_claim_that_another_process_holds_the_project() {
    let project = BinaryProject::new();

    let output = project.run(&["--mode", "client", "status"]);

    let message = stderr(&output);
    assert!(!output.status.success());
    assert!(
        message.contains("the daemon of the project cannot be used"),
        "{message}"
    );
    assert!(!message.contains("holds the project"), "{message}");
}

#[test]
fn a_directory_that_is_not_a_project_says_how_to_make_it_one() {
    let directory = tempfile::tempdir().unwrap();

    let output = std::process::Command::new(env!("CARGO_BIN_EXE_precision"))
        .arg("--project")
        .arg(directory.path())
        .arg("status")
        .output()
        .unwrap();

    assert!(!output.status.success());
    assert!(
        stderr(&output).contains("run `precision init` for it first"),
        "{}",
        stderr(&output)
    );
}
