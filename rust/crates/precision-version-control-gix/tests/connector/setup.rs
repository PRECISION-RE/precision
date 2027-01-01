//! What the connector installs in a repository.

use std::fs;

use precision_version_control::VersionControlError;
use precision_version_control_gix::{GixVersionControl, RepositorySetup};

use crate::common::TestRepository;
use crate::constants::LOCAL_STATE_DIRECTORY;

#[test]
fn a_new_repository_gets_the_ignore_line_the_attributes_and_the_merge_driver() {
    isolate!();
    let repository = TestRepository::new();

    let ignore = fs::read_to_string(repository.root().join(".gitignore")).unwrap();
    assert!(ignore.lines().any(|line| line == ".precision/"));
    let attributes = fs::read_to_string(repository.root().join(".gitattributes")).unwrap();
    assert!(
        attributes
            .lines()
            .any(|line| line == "precision/** merge=precision text eol=lf")
    );
    assert_eq!(
        repository
            .git_output(&["config", "--local", "--get", "merge.precision.driver"])
            .trim(),
        "precision merge-driver %O %A %B %P"
    );
    assert_eq!(
        repository
            .git_output(&["config", "--local", "--get", "merge.precision.name"])
            .trim(),
        "Precision semantic merge of claim files"
    );
}

#[test]
fn git_applies_the_driver_to_the_project_tree_and_ignores_the_local_state() {
    isolate!();
    let repository = TestRepository::new();
    let entity = "precision/entities/runtime_image/000000000040/1000.jsonl";

    let attribute = repository.git_output(&["check-attr", "merge", "eol", "--", entity]);
    assert!(attribute.contains("merge: precision"), "{attribute}");
    assert!(attribute.contains("eol: lf"), "{attribute}");
    let other = repository.git_output(&["check-attr", "merge", "--", "src/main.rs"]);
    assert!(other.contains("merge: unspecified"), "{other}");
    let ignored = repository.git(&["check-ignore", "-q", ".precision/state.redb"]);
    assert!(ignored.status.success());
}

#[test]
fn installing_twice_changes_nothing() {
    isolate!();
    let repository = TestRepository::new();
    let before_ignore = fs::read_to_string(repository.root().join(".gitignore")).unwrap();
    let before_attributes = fs::read_to_string(repository.root().join(".gitattributes")).unwrap();
    let before_config = fs::read_to_string(repository.root().join(".git").join("config")).unwrap();

    GixVersionControl::initialize(
        repository.root(),
        &RepositorySetup::new("precision merge-driver", LOCAL_STATE_DIRECTORY),
    )
    .unwrap();

    assert_eq!(
        fs::read_to_string(repository.root().join(".gitignore")).unwrap(),
        before_ignore
    );
    assert_eq!(
        fs::read_to_string(repository.root().join(".gitattributes")).unwrap(),
        before_attributes
    );
    let after_config = fs::read_to_string(repository.root().join(".git").join("config")).unwrap();
    assert_eq!(after_config.matches("[merge \"precision\"]").count(), 1);
    assert!(
        after_config.contains("name = Test Person"),
        "the user's own settings are kept"
    );
    assert!(before_config.contains("name = Test Person"));
}

#[test]
fn the_lines_of_the_user_are_kept_when_the_setup_adds_its_own() {
    isolate!();
    let directory = tempfile::tempdir().unwrap();
    fs::write(directory.path().join(".gitignore"), "target/").unwrap();
    fs::write(directory.path().join(".gitattributes"), "*.png binary\n").unwrap();

    GixVersionControl::initialize(
        directory.path(),
        &RepositorySetup::new("p merge-driver", LOCAL_STATE_DIRECTORY),
    )
    .unwrap();

    assert_eq!(
        fs::read_to_string(directory.path().join(".gitignore")).unwrap(),
        "target/\n.precision/\n"
    );
    assert_eq!(
        fs::read_to_string(directory.path().join(".gitattributes")).unwrap(),
        "*.png binary\nprecision/** merge=precision text eol=lf\n"
    );
}

#[test]
fn a_held_ignore_lock_writes_nothing_and_refuses_the_install() {
    isolate!();
    let directory = tempfile::tempdir().unwrap();
    fs::write(directory.path().join(".gitignore"), "target/\n").unwrap();
    fs::write(directory.path().join(".gitignore.lock"), b"").unwrap();

    let refused = GixVersionControl::initialize(
        directory.path(),
        &RepositorySetup::new("precision merge-driver", LOCAL_STATE_DIRECTORY),
    );

    assert!(refused.is_err(), "{refused:?}");
    assert_eq!(
        fs::read_to_string(directory.path().join(".gitignore")).unwrap(),
        "target/\n"
    );
}

#[test]
fn a_directory_without_a_repository_is_not_a_repository() {
    isolate!();
    let directory = tempfile::tempdir().unwrap();

    let refused = GixVersionControl::open(directory.path());

    assert!(matches!(
        refused,
        Err(VersionControlError::NotARepository { .. })
    ));
}

#[test]
fn a_repository_entry_the_library_cannot_open_is_a_failure_with_its_cause() {
    isolate!();
    let directory = tempfile::tempdir().unwrap();
    fs::write(directory.path().join(".git"), "this is not a repository").unwrap();

    let refused = GixVersionControl::open(directory.path());

    let Err(VersionControlError::RepositoryEntryBroken { entry, source }) = &refused else {
        panic!("the entry leads to no repository: {refused:?}");
    };
    assert_eq!(entry, &directory.path().join(".git"));
    // The cause is that of the library, which says what it read in the entry.
    assert!(
        source.to_string().contains("this is not a repository"),
        "{source}"
    );
}

#[test]
fn the_ignore_line_names_the_state_directory_the_caller_hands_over() {
    isolate!();
    let directory = tempfile::tempdir().unwrap();

    GixVersionControl::initialize(
        directory.path(),
        &RepositorySetup::new("p merge-driver", ".elsewhere"),
    )
    .unwrap();

    assert_eq!(
        fs::read_to_string(directory.path().join(".gitignore")).unwrap(),
        ".elsewhere/\n"
    );
}

#[test]
fn a_directory_that_is_not_a_repository_is_not_opened() {
    isolate!();
    let directory = tempfile::tempdir().unwrap();
    assert!(GixVersionControl::open(directory.path()).is_err());
}

#[test]
fn a_repository_metadata_failure_is_preserved_when_opening_and_initializing() {
    isolate!();
    let directory = tempfile::tempdir().unwrap();
    let invalid = directory.path().join("invalid\0path");

    let opened = GixVersionControl::open(&invalid);
    let initialized = GixVersionControl::initialize(
        &invalid,
        &RepositorySetup::new("precision merge-driver", LOCAL_STATE_DIRECTORY),
    );

    for refused in [opened, initialized] {
        let Err(VersionControlError::Io { path, source }) = refused else {
            panic!("metadata failure must retain its source: {refused:?}");
        };
        assert_eq!(path, invalid.join(".git"));
        assert_ne!(source.kind(), std::io::ErrorKind::NotFound);
    }
}

#[cfg(unix)]
#[test]
fn a_dangling_repository_link_is_damaged_rather_than_absent() {
    isolate!();
    let directory = tempfile::tempdir().unwrap();
    let entry = directory.path().join(".git");
    std::os::unix::fs::symlink(directory.path().join("absent"), &entry).unwrap();

    let refused = GixVersionControl::initialize(
        directory.path(),
        &RepositorySetup::new("precision merge-driver", LOCAL_STATE_DIRECTORY),
    );

    assert!(matches!(
        refused,
        Err(VersionControlError::RepositoryEntryBroken { .. })
    ));
    assert!(fs::symlink_metadata(entry).unwrap().is_symlink());
}
