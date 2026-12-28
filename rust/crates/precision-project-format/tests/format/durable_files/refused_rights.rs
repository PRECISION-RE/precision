//! Changes of a file that the rights of the account refuse, which no wait can lift.

use std::cell::Cell;
use std::fs;
use std::path::Path;
use std::process::Command;

use precision_project_format::{
    FileChangeError, FileChangeRefusal, HeldFileWait, change_file_over,
};
use precision_resource_bounds::ResourceBounds;

use super::constants::{ENTITY_FILE_NAME, EVERY_ACCOUNT, ORIGINAL_BYTES, REPLACEMENT_BYTES};

/// Runs `icacls` on `path`: Windows offers no way to edit rights to a program without unsafe code.
fn icacls(path: &Path, arguments: &[&str]) {
    let output = Command::new("icacls")
        .arg(path)
        .args(arguments)
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
}

#[test]
fn a_file_whose_deletion_is_denied_is_refused_at_the_first_denial() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join(ENTITY_FILE_NAME);
    fs::write(&path, ORIGINAL_BYTES).unwrap();
    icacls(&path, &["/deny", &format!("{EVERY_ACCOUNT}:(DE)")]);
    icacls(root.path(), &["/deny", &format!("{EVERY_ACCOUNT}:(DC)")]);
    let attempts = Cell::new(0);

    let outcome = change_file_over(
        &path,
        Some(REPLACEMENT_BYTES),
        &ResourceBounds::default(),
        &mut HeldFileWait::default(),
        |_| {
            attempts.set(attempts.get() + 1);
            true
        },
    );

    icacls(root.path(), &["/remove:d", EVERY_ACCOUNT]);
    icacls(&path, &["/remove:d", EVERY_ACCOUNT]);
    let Err(FileChangeError::Change(error)) = outcome else {
        panic!("a refused change is required: {outcome:?}");
    };
    assert!(
        matches!(
            FileChangeRefusal::carried_by(&error),
            Some(FileChangeRefusal::Denied { .. })
        ),
        "{error:?}"
    );
    // One look before anything is staged, and one attempt.
    assert_eq!(attempts.get(), 2);
    assert_eq!(fs::read(&path).unwrap(), ORIGINAL_BYTES);
}
