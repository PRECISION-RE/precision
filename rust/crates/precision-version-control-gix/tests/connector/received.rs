//! What a repository received from someone else may hold: links where files belong.

use std::fs;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

use precision_version_control::{VersionControl, VersionControlError};
use precision_version_control_gix::{GixVersionControl, RepositorySetup};

use crate::common::{TestRepository, git_in};
use crate::constants::LOCAL_STATE_DIRECTORY;

fn git(root: &Path, arguments: &[&str]) -> String {
    let output = git_in(root, arguments);
    assert!(
        output.status.success(),
        "git {arguments:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap()
}

/// A symbolic link, to a file or to a folder, as git makes one.
fn link(at: &Path, target: &Path) {
    #[cfg(unix)]
    std::os::unix::fs::symlink(target, at).unwrap();
    #[cfg(windows)]
    if target.is_dir() {
        std::os::windows::fs::symlink_dir(target, at).unwrap();
    } else {
        std::os::windows::fs::symlink_file(target, at).unwrap();
    }
}

/// Stages `path` under this exact name, as a clone of another system could bring it.
fn stage(root: &Path, path: &str, mode: &str, content: &str) {
    let mut child = Command::new("git")
        .args(["hash-object", "-w", "--stdin"])
        .current_dir(root)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(content.as_bytes())
        .unwrap();
    let blob = String::from_utf8(child.wait_with_output().unwrap().stdout).unwrap();
    git(
        root,
        &[
            "-c",
            "core.protectNTFS=false",
            "update-index",
            "--add",
            "--cacheinfo",
            &format!("{mode},{},{path}", blob.trim()),
        ],
    );
}

#[test]
fn a_checkpoint_reads_no_managed_file_through_a_link() {
    let repository = TestRepository::new();
    let root = repository.root();
    repository.write("precision/project.json", "{}\n");
    let secret = tempfile::NamedTempFile::new().unwrap();
    fs::write(secret.path(), "private\n").unwrap();
    for managed in [".gitattributes", ".gitignore"] {
        let path = root.join(managed);
        let kept = fs::read(&path).unwrap();
        fs::remove_file(&path).unwrap();
        link(&path, secret.path());

        let error = repository
            .connector
            .write_checkpoint(&repository.request())
            .unwrap_err();
        assert!(matches!(error, VersionControlError::Linked(_)), "{error:?}");
        let error = repository.connector.status().unwrap_err();
        assert!(matches!(error, VersionControlError::Linked(_)), "{error:?}");
        let error = GixVersionControl::open(root).unwrap_err();
        assert!(matches!(error, VersionControlError::Linked(_)), "{error:?}");

        fs::remove_file(&path).unwrap();
        fs::write(&path, kept).unwrap();
    }
}

#[test]
fn initialization_creates_nothing_in_a_folder_that_holds_a_linked_project() {
    let folder = tempfile::tempdir().unwrap();
    let neighbour = tempfile::tempdir().unwrap();
    link(&folder.path().join("precision"), neighbour.path());

    let error = GixVersionControl::initialize(
        folder.path(),
        &RepositorySetup::new("precision merge-driver", LOCAL_STATE_DIRECTORY),
    )
    .unwrap_err();
    assert!(matches!(error, VersionControlError::Linked(_)), "{error:?}");
    assert!(!folder.path().join(".git").exists());
    assert!(!folder.path().join(".gitignore").exists());
}

#[test]
fn a_checkpoint_replaces_a_tracked_link_at_the_project_directory_in_the_index() {
    let repository = TestRepository::new();
    let root = repository.root();
    stage(root, "precision", "120000", "../neighbour/precision");
    git(root, &["commit", "-q", "-m", "a linked project"]);
    repository.write("precision/project.json", "{}\n");

    let written = repository
        .connector
        .write_checkpoint(&repository.request())
        .unwrap();
    repository.connector.advance(&written).unwrap();

    assert_eq!(
        git(root, &["ls-files", "--stage", "precision"])
            .lines()
            .count(),
        1
    );
    assert_eq!(git(root, &["status", "--porcelain", "precision"]), "");
}

#[cfg(feature = "fault-injection")]
#[test]
fn a_repository_of_another_account_is_refused_whatever_its_own_configuration_says() {
    let repository = TestRepository::new();
    let root = repository.root();
    let name = root.display().to_string().replace('\\', "/");
    let mut config = fs::OpenOptions::new()
        .append(true)
        .open(root.join(".git/config"))
        .unwrap();
    writeln!(config, "[safe]\n\tdirectory = {name}\n\tdirectory = *").unwrap();
    drop(config);

    let refused = |error: VersionControlError| {
        assert!(
            matches!(&error, VersionControlError::RepositoryNotOwned { path } if path == root),
            "{error:?}"
        );
    };
    refused(GixVersionControl::open_as_foreign(root).unwrap_err());

    let other = tempfile::NamedTempFile::new().unwrap();
    fs::write(other.path(), "[safe]\n\tdirectory = *\n").unwrap();
    let mut config = fs::OpenOptions::new()
        .append(true)
        .open(root.join(".git/config"))
        .unwrap();
    let included = other.path().display().to_string().replace('\\', "/");
    writeln!(config, "[include]\n\tpath = {included}").unwrap();
    drop(config);
    refused(GixVersionControl::open_as_foreign(root).unwrap_err());
    // The same repository owned by this account opens.
    GixVersionControl::open(root).unwrap();
}
