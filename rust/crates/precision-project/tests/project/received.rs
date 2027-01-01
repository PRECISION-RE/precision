//! A project that came from somewhere else, and one that a pull changes under an open session.

use std::fs;
use std::path::Path;
#[cfg(windows)]
use std::process::Command;

use precision_claims::SourceClass;
use precision_journal::JournalError;
use precision_project::{CheckpointReason, ProjectError, lift_store_layout};
use precision_store::Store;
use precision_store_redb::RedbStore;
use precision_version_control::VersionControlError;

use crate::common::{
    TestProject, Workspace, append_claim, assert_edit, attribution, name_claim, options, record,
    with_opening_memory,
};

/// A link to a folder that needs no right of its own: a junction on Windows, a symbolic link elsewhere.
fn link_folder(link: &Path, target: &Path) {
    #[cfg(windows)]
    {
        // The command prompt reads a forward slash as the start of a switch.
        let status = Command::new("cmd")
            .args(["/D", "/C", "mklink", "/J"])
            .arg(link.components().collect::<std::path::PathBuf>())
            .arg(target)
            .stdout(std::process::Stdio::null())
            .status()
            .unwrap();
        assert!(status.success());
    }
    #[cfg(unix)]
    std::os::unix::fs::symlink(target, link).unwrap();
}

fn is_empty(folder: &Path) -> bool {
    fs::read_dir(folder).unwrap().next().is_none()
}

#[test]
fn a_link_that_appears_during_a_session_is_written_through_by_nothing() {
    let workspace = Workspace::new();
    let (project, _) = workspace.open();
    append_claim(
        &project,
        &name_claim(0x1000, "first", SourceClass::HumanDecision),
        &attribution("cli", "operator"),
    );
    let outside = tempfile::tempdir().unwrap();
    let entities = workspace.root().join("precision").join("entities");
    fs::remove_dir_all(&entities).unwrap();
    link_folder(&entities, outside.path());

    let claim = name_claim(0x2000, "second", SourceClass::HumanDecision);
    let error = project
        .append(attribution("cli", "operator"), vec![assert_edit(&claim)])
        .unwrap_err();
    assert!(
        matches!(error, ProjectError::Journal(JournalError::Linked(_))),
        "{error:?}"
    );
    assert!(is_empty(outside.path()));

    // A commit is made of what the journal recorded, so nothing the link leads to enters it.
    project.checkpoint(CheckpointReason::Idle).unwrap();
    assert!(is_empty(outside.path()));
    let committed = workspace.git_output(&["ls-tree", "-r", "HEAD", "precision/entities"]);
    assert!(committed.starts_with("100644 blob "), "{committed}");
}

#[test]
fn a_managed_file_that_became_a_link_is_read_into_no_commit() {
    let workspace = Workspace::new();
    let (project, _) = workspace.open();
    append_claim(
        &project,
        &name_claim(0x1000, "first", SourceClass::HumanDecision),
        &attribution("cli", "operator"),
    );
    let outside = tempfile::tempdir().unwrap();
    let ignore = workspace.root().join(".gitignore");
    fs::remove_file(&ignore).unwrap();
    link_folder(&ignore, outside.path());

    let error = project.checkpoint(CheckpointReason::Idle).unwrap_err();
    assert!(
        matches!(
            error,
            ProjectError::VersionControl(VersionControlError::Linked(_))
        ),
        "{error:?}"
    );
    // No commit was made: HEAD names none.
    let head = workspace.git(&["rev-parse", "--verify", "-q", "HEAD"]);
    assert_eq!(String::from_utf8_lossy(&head.stdout), "");
}

#[test]
fn a_linked_project_tree_is_refused_at_the_opening() {
    let workspace = Workspace::new();
    let neighbour = tempfile::tempdir().unwrap();
    link_folder(&workspace.root().join("precision"), neighbour.path());

    let error = workspace.try_open(options()).unwrap_err();
    assert!(matches!(error, ProjectError::Linked(_)), "{error:?}");
    assert!(is_empty(neighbour.path()));
}

#[test]
fn a_tracked_local_state_is_refused_at_the_opening_and_during_a_session() {
    let workspace = Workspace::new();
    let (project, _) = workspace.open();
    project.refuse_received_state().unwrap();
    fs::write(workspace.root().join(".precision/inputs.json"), "{}").unwrap();
    workspace.git_output(&["add", "-f", ".precision/inputs.json"]);

    let error = project.refuse_received_state().unwrap_err();
    assert!(
        matches!(error, ProjectError::LocalStateTracked { .. }),
        "{error:?}"
    );
    drop(project);
    let error = workspace.try_open(options()).unwrap_err();
    assert!(
        matches!(error, ProjectError::LocalStateTracked { .. }),
        "{error:?}"
    );
}

/// Nothing is asked through a link that a repository holds: what it leads to holds a repository entry here, which a
/// look through the link would answer with, and no store, which a look for one would report as no project.
#[test]
fn a_tracked_link_at_the_local_state_is_judged_before_anything_follows_it() {
    let workspace = Workspace::new();
    let outside = tempfile::tempdir().unwrap();
    fs::write(outside.path().join(".git"), "").unwrap();
    link_folder(&workspace.root().join(".precision"), outside.path());
    fs::write(workspace.root().join("target.txt"), "elsewhere").unwrap();
    let blob = workspace.git_output(&["hash-object", "-w", "target.txt"]);
    workspace.git_output(&[
        "update-index",
        "--add",
        "--cacheinfo",
        &format!("120000,{},.precision", blob.trim()),
    ]);

    let tracked = |error: &ProjectError| matches!(error, ProjectError::LocalStateTracked { .. });
    let error = workspace.try_open(options()).unwrap_err();
    assert!(tracked(&error), "{error:?}");
    let error = lift_store_layout::<RedbStore, _>(
        workspace.root(),
        &workspace.connector(),
        &options(),
        &record("cli", "operator", None),
    )
    .unwrap_err();
    assert!(tracked(&error), "{error:?}");
}

/// A process that lifted a store it holds opens the project over it, without reaching the store by its path again.
#[test]
fn a_held_store_is_opened_over_no_tracked_local_state() {
    let workspace = Workspace::new();
    drop(workspace.open());
    let store = RedbStore::open(&workspace.root().join(".precision/state.redb")).unwrap();
    fs::write(workspace.root().join(".precision/brought"), "").unwrap();
    workspace.git_output(&["add", "-f", ".precision/brought"]);

    let error = with_opening_memory(options(), |options, memory| {
        TestProject::open_on(
            workspace.root(),
            store,
            workspace.connector(),
            options,
            memory,
            &|| Ok(()),
        )
    })
    .unwrap_err();
    assert!(
        matches!(error, ProjectError::LocalStateTracked { .. }),
        "{error:?}"
    );
}
