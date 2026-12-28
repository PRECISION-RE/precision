//! The refusals of a guarded change on Windows, where another program can hold a file.

use std::cell::Cell;
use std::fs;
use std::path::Path;
use std::thread;

use precision_project_format::{
    FileChange, FileChangeError, FileChangeRefusal, HeldFileWait, change_file_over, read_held_file,
};
use precision_resource_bounds::ResourceBounds;

use super::constants::{
    ENTITY_FILE_NAME, GENERIC_READ, HOLD_INSTANT, ORIGINAL_BYTES, REPLACEMENT_BYTES, SHARE_NOTHING,
    SHARE_READ,
};
use super::held_files::hold;

#[test]
fn a_read_waits_for_a_holder_that_shares_nothing() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join(ENTITY_FILE_NAME);
    fs::write(&path, ORIGINAL_BYTES).unwrap();
    let held = hold(&path, GENERIC_READ, SHARE_NOTHING);

    let read = thread::scope(|scope| {
        scope.spawn(move || {
            thread::sleep(HOLD_INSTANT);
            drop(held);
        });
        read_held_file(
            &path,
            &ResourceBounds::default(),
            &mut HeldFileWait::default(),
        )
    });

    assert_eq!(read.unwrap(), ORIGINAL_BYTES);
}

/// Runs a guarded replacement of `path` and counts the attempts.
///
/// The content is asked about once before anything is staged, then once an attempt.
fn replace_counting(
    path: &Path,
    wait: &mut HeldFileWait,
) -> (u32, Result<FileChange, FileChangeError>) {
    let attempts = Cell::new(0);
    let outcome = change_file_over(
        path,
        Some(REPLACEMENT_BYTES),
        &ResourceBounds::default(),
        wait,
        |_| {
            attempts.set(attempts.get() + 1);
            true
        },
    );
    (attempts.get() - 1, outcome)
}

/// The refusal a guarded change failed with.
fn refusal_of(outcome: &Result<FileChange, FileChangeError>) -> &FileChangeRefusal {
    let Err(FileChangeError::Change(error)) = outcome else {
        panic!("a refused change is required: {outcome:?}");
    };
    FileChangeRefusal::carried_by(error)
        .unwrap_or_else(|| panic!("a typed refusal is required: {error:?}"))
}

#[test]
fn a_read_only_target_is_refused_at_the_first_denial() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join(ENTITY_FILE_NAME);
    fs::write(&path, ORIGINAL_BYTES).unwrap();
    let writable = fs::metadata(&path).unwrap().permissions();
    let mut read_only = writable.clone();
    read_only.set_readonly(true);
    fs::set_permissions(&path, read_only).unwrap();

    let (attempts, outcome) = replace_counting(&path, &mut HeldFileWait::default());

    fs::set_permissions(&path, writable).unwrap();
    assert_eq!(attempts, 1);
    assert!(
        matches!(refusal_of(&outcome), FileChangeRefusal::ReadOnly { .. }),
        "{outcome:?}"
    );
}

#[test]
fn a_command_whose_wait_is_spent_refuses_the_next_held_file_at_its_first_denial() {
    let root = tempfile::tempdir().unwrap();
    let [first, second] = ["first", "second"].map(|name| {
        let path = root.path().join(name);
        fs::write(&path, ORIGINAL_BYTES).unwrap();
        path
    });
    let holders = [&first, &second].map(|path| hold(path, GENERIC_READ, SHARE_READ));
    let mut wait = HeldFileWait::default();

    let (first_attempts, first_outcome) = replace_counting(&first, &mut wait);
    let (second_attempts, second_outcome) = replace_counting(&second, &mut wait);

    drop(holders);
    assert!(first_attempts > 1, "{first_attempts}");
    assert_eq!(second_attempts, 1);
    for outcome in [first_outcome, second_outcome] {
        assert!(
            matches!(refusal_of(&outcome), FileChangeRefusal::HeldOpen { .. }),
            "{outcome:?}"
        );
    }
}
