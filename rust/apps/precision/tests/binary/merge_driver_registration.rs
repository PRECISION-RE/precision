//! The merge driver entry of a repository is ensured every time the binary opens the project.

use std::fs;
use std::path::Path;

use crate::support::{BinaryProject, stderr};

/// The driver of the binary as the registration writes it: the program in quotes, then the merge-driver subcommand and
/// the placeholders of the merge.
fn expected_driver(program: &str) -> String {
    format!("\"{program}\" merge-driver %O %A %B %P")
}

fn running_binary() -> String {
    env!("CARGO_BIN_EXE_precision").replace('\\', "/")
}

#[test]
fn a_fresh_clone_opened_by_the_binary_gets_a_driver_that_runs_the_binary() {
    let project = BinaryProject::new();
    let _input = project.load_small_image();
    project.succeed(&["checkpoint"]);
    let clone = project.clone_project();
    let missing = std::process::Command::new("git")
        .args(["config", "--local", "--get", "merge.precision.driver"])
        .current_dir(clone.root())
        .output()
        .unwrap();
    assert!(!missing.status.success(), "a clone carries no driver entry");

    let opened = clone.run(&["status"]);

    assert!(opened.status.success(), "{}", stderr(&opened));
    let driver = clone.git(&["config", "--local", "--get", "merge.precision.driver"]);
    let driver = driver.trim_end();
    assert_eq!(driver, expected_driver(&running_binary()));
    assert!(Path::new(&running_binary()).is_file());
}

#[test]
fn a_driver_naming_a_moved_binary_is_repaired_to_the_running_binary() {
    let project = BinaryProject::new();
    project.git(&[
        "config",
        "--local",
        "merge.precision.driver",
        "\"C:/moved/precision.exe\" merge-driver %O %A %B %P",
    ]);

    let opened = project.run(&["status"]);

    assert!(opened.status.success(), "{}", stderr(&opened));
    let driver = project.git(&["config", "--local", "--get", "merge.precision.driver"]);
    assert_eq!(driver.trim_end(), expected_driver(&running_binary()));
    assert!(
        stderr(&opened).contains("it names this binary now"),
        "{}",
        stderr(&opened)
    );
}

#[test]
fn a_customised_driver_is_kept_and_reported_at_every_opening() {
    let project = BinaryProject::new();
    project.git(&["config", "--local", "merge.precision.name", "mine"]);
    project.git(&[
        "config",
        "--local",
        "merge.precision.driver",
        "mytool %O %A %B %P",
    ]);
    let warning = "not Precision's and is kept: mytool %O %A %B %P";

    let first = project.run(&["status"]);
    let second = project.run(&["status"]);

    assert!(first.status.success(), "{}", stderr(&first));
    assert!(stderr(&first).contains(warning), "{}", stderr(&first));
    assert!(stderr(&second).contains(warning), "{}", stderr(&second));
    let driver = project.git(&["config", "--local", "--get", "merge.precision.driver"]);
    assert_eq!(driver.trim_end(), "mytool %O %A %B %P");
}

#[test]
fn a_read_only_repository_configuration_is_replaced_by_the_registration() {
    let project = BinaryProject::new();
    let _input = project.load_small_image();
    project.succeed(&["checkpoint"]);
    let clone = project.clone_project();
    let config = clone.root().join(".git").join("config");
    let original = fs::metadata(&config).unwrap().permissions();
    let mut readonly = original.clone();
    readonly.set_readonly(true);
    fs::set_permissions(&config, readonly).unwrap();

    let opened = clone.run(&["status"]);

    fs::set_permissions(&config, original).unwrap();
    assert!(opened.status.success(), "{}", stderr(&opened));
    assert!(
        !stderr(&opened).contains("could not be registered"),
        "{}",
        stderr(&opened)
    );
    let driver = clone.git(&["config", "--local", "--get", "merge.precision.driver"]);
    assert_eq!(driver.trim_end(), expected_driver(&running_binary()));
}

#[test]
fn a_held_configuration_lock_does_not_block_the_open_and_leaves_the_configuration_unchanged() {
    let project = BinaryProject::new();
    let _input = project.load_small_image();
    project.succeed(&["checkpoint"]);
    let clone = project.clone_project();
    let config = clone.root().join(".git").join("config");
    let before = fs::read(&config).unwrap();
    let lock = clone.root().join(".git").join("config.lock");
    fs::write(&lock, b"").unwrap();

    let opened = clone.run(&["status"]);

    assert!(opened.status.success(), "{}", stderr(&opened));
    assert!(
        stderr(&opened).contains("the merge driver of the repository could not be registered"),
        "{}",
        stderr(&opened)
    );
    assert_eq!(fs::read(&config).unwrap(), before);
    assert!(
        lock.is_file(),
        "the lock of the other writer is left in place"
    );
}
