//! The merge driver entry of a repository is ensured at every open: written when missing, refreshed when it is
//! Precision's own and names another program, and kept when the user customised it.

use std::fs;

use precision_version_control::{MergeDriverRegistration, VersionControl, VersionControlError};

use crate::common::TestRepository;

const DRIVER: &str = "precision merge-driver %O %A %B %P";

fn configured_driver(repository: &TestRepository) -> String {
    repository
        .git_output(&["config", "--local", "--get", "merge.precision.driver"])
        .trim_end()
        .to_owned()
}

fn remove_entry(repository: &TestRepository) {
    repository.git_output(&["config", "--local", "--unset", "merge.precision.driver"]);
    repository.git_output(&["config", "--local", "--unset", "merge.precision.name"]);
}

#[test]
fn a_held_configuration_lock_writes_nothing_and_fails_the_registration() {
    isolate!();
    let repository = TestRepository::new();
    remove_entry(&repository);
    let config = repository.root().join(".git").join("config");
    let before = fs::read(&config).unwrap();
    let lock = repository.root().join(".git").join("config.lock");
    fs::write(&lock, b"").unwrap();

    let refused = repository
        .connector
        .ensure_merge_driver("precision merge-driver");

    assert!(
        matches!(
            &refused,
            Err(VersionControlError::Git { operation, .. })
                if *operation == "lock the repository configuration"
        ),
        "{refused:?}"
    );
    assert_eq!(fs::read(&config).unwrap(), before);
    assert!(
        lock.is_file(),
        "the lock of the other writer is left in place"
    );
}

#[test]
fn a_registration_keeps_the_entries_of_the_user_byte_for_byte() {
    isolate!();
    let repository = TestRepository::new();
    let config = repository.root().join(".git").join("config");
    let own = "[core]\n\trepositoryformatversion = 0\n\t# the user's own comment\n\teditor = nano\n[alias]\n\tco = checkout\n";
    fs::write(&config, own).unwrap();

    let outcome = repository
        .connector
        .ensure_merge_driver("precision merge-driver")
        .unwrap();

    assert_eq!(outcome, MergeDriverRegistration::Registered);
    let after = fs::read_to_string(&config).unwrap();
    assert!(
        after.starts_with(own),
        "the user's entries are kept byte for byte: {after}"
    );
    assert_eq!(configured_driver(&repository), DRIVER);
}

#[test]
fn a_registered_entry_naming_the_current_command_is_current() {
    isolate!();
    let repository = TestRepository::new();

    let outcome = repository
        .connector
        .ensure_merge_driver("precision merge-driver")
        .unwrap();

    assert_eq!(outcome, MergeDriverRegistration::Current);
    assert_eq!(configured_driver(&repository), DRIVER);
}

#[test]
fn a_repository_without_an_entry_gets_one() {
    isolate!();
    let repository = TestRepository::new();
    repository.git_output(&["config", "--local", "--unset", "merge.precision.driver"]);
    repository.git_output(&["config", "--local", "--unset", "merge.precision.name"]);

    let outcome = repository
        .connector
        .ensure_merge_driver("precision merge-driver")
        .unwrap();

    assert_eq!(outcome, MergeDriverRegistration::Registered);
    assert_eq!(configured_driver(&repository), DRIVER);
}

#[test]
fn a_precision_entry_naming_a_moved_binary_is_refreshed_to_the_current_path() {
    isolate!();
    let repository = TestRepository::new();
    let moved = "\"C:/moved/precision.exe\" merge-driver";

    let outcome = repository.connector.ensure_merge_driver(moved).unwrap();

    assert_eq!(
        outcome,
        MergeDriverRegistration::Refreshed {
            previous: DRIVER.to_owned()
        }
    );
    assert_eq!(
        configured_driver(&repository),
        format!("{moved} %O %A %B %P")
    );
}

#[test]
fn a_customised_entry_is_kept_and_reported_with_the_driver_it_names() {
    isolate!();
    let repository = TestRepository::new();
    repository.git_output(&[
        "config",
        "--local",
        "merge.precision.driver",
        "mytool %O %A %B %P",
    ]);
    repository.git_output(&["config", "--local", "merge.precision.name", "mine"]);

    let outcome = repository
        .connector
        .ensure_merge_driver("precision merge-driver")
        .unwrap();

    assert_eq!(
        outcome,
        MergeDriverRegistration::Customised {
            driver: "mytool %O %A %B %P".to_owned()
        }
    );
    assert_eq!(configured_driver(&repository), "mytool %O %A %B %P");
}
