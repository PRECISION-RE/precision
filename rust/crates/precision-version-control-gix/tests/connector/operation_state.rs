//! Each git operation that stopped before its conclusion is reported; a clean repository reports none.

use precision_version_control::{GitOperation, VersionControl};

use crate::common::TestRepository;

/// A repository whose branches `main` and `topic` change the same line of `file.txt` differently; `main` is checked
/// out.
fn diverged() -> TestRepository {
    let repository = TestRepository::new();
    repository.git_output(&["checkout", "-q", "-B", "main"]);
    commit(&repository, "file.txt", "base\n", "base");
    repository.git_output(&["checkout", "-q", "-b", "topic"]);
    commit(&repository, "file.txt", "topic\n", "topic");
    repository.git_output(&["checkout", "-q", "main"]);
    commit(&repository, "file.txt", "main\n", "main");
    repository
}

fn commit(repository: &TestRepository, relative: &str, content: &str, message: &str) {
    repository.write(relative, content);
    repository.git_output(&["add", relative]);
    repository.git_output(&["commit", "-q", "-m", message]);
}

/// Runs a command that must stop on a conflict, so it must fail.
fn stopped_by_a_conflict(repository: &TestRepository, arguments: &[&str]) {
    let output = repository.git(arguments);
    assert!(
        !output.status.success(),
        "git {arguments:?} was expected to stop on a conflict"
    );
}

fn operation(repository: &TestRepository) -> Option<GitOperation> {
    repository.connector.operation_in_progress().unwrap()
}

#[test]
fn a_repository_with_no_operation_reports_none() {
    isolate!();
    let repository = diverged();

    assert_eq!(operation(&repository), None);
}

#[test]
fn a_merge_stopped_by_a_conflict_is_reported_as_a_merge() {
    isolate!();
    let repository = diverged();
    stopped_by_a_conflict(&repository, &["merge", "--no-edit", "topic"]);

    assert_eq!(operation(&repository), Some(GitOperation::Merge));
}

#[test]
fn a_cherry_pick_stopped_by_a_conflict_is_reported_as_a_cherry_pick() {
    isolate!();
    let repository = diverged();
    stopped_by_a_conflict(&repository, &["cherry-pick", "topic"]);

    assert_eq!(operation(&repository), Some(GitOperation::CherryPick));
}

#[test]
fn a_revert_stopped_by_a_conflict_is_reported_as_a_revert() {
    isolate!();
    let repository = diverged();
    stopped_by_a_conflict(&repository, &["revert", "--no-edit", "topic"]);

    assert_eq!(operation(&repository), Some(GitOperation::Revert));
}

#[test]
fn a_rebase_stopped_by_a_conflict_is_reported_as_a_rebase() {
    isolate!();
    let repository = diverged();
    repository.git_output(&["checkout", "-q", "topic"]);
    stopped_by_a_conflict(&repository, &["rebase", "main"]);

    assert_eq!(operation(&repository), Some(GitOperation::Rebase));
}

#[test]
fn a_started_bisection_is_reported_as_a_bisect() {
    isolate!();
    let repository = diverged();
    repository.git_output(&["bisect", "start"]);

    assert_eq!(operation(&repository), Some(GitOperation::Bisect));
}

#[test]
fn a_stash_pop_stopped_by_a_conflict_leaves_unmerged_entries_without_a_merge_head() {
    isolate!();
    let repository = TestRepository::new();
    repository.git_output(&["checkout", "-q", "-B", "main"]);
    commit(&repository, "file.txt", "base\n", "base");
    repository.write("file.txt", "stashed\n");
    repository.git_output(&["stash", "-q"]);
    commit(&repository, "file.txt", "moved\n", "moved");
    stopped_by_a_conflict(&repository, &["stash", "pop", "-q"]);

    assert!(!repository.root().join(".git").join("MERGE_HEAD").exists());
    assert_eq!(operation(&repository), Some(GitOperation::UnmergedEntries));
}
