//! A guarded change overwrites only content its caller accepts to lose.

use std::fs;
use std::path::Path;

use precision_project_format::{FileChange, HeldFileWait, change_file_over};
use precision_resource_bounds::ResourceBounds;

use super::constants::{ENTITY_FILE_NAME, ORIGINAL_BYTES, REPLACEMENT_BYTES};

/// Content another program wrote, which no caller of these tests accepts to lose.
const OUTSIDE_BYTES: &[u8] = b"content written by another program";

fn change(path: &Path, replacement: Option<&[u8]>, accepted: Option<&[u8]>) -> FileChange {
    change_file_over(
        path,
        replacement,
        &ResourceBounds::default(),
        &mut HeldFileWait::default(),
        |found| found == accepted,
    )
    .unwrap()
}

#[test]
fn accepted_content_is_replaced_and_content_already_written_is_left_alone() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join(ENTITY_FILE_NAME);
    fs::write(&path, ORIGINAL_BYTES).unwrap();

    let made = change(&path, Some(REPLACEMENT_BYTES), Some(ORIGINAL_BYTES));
    let again = change(&path, Some(REPLACEMENT_BYTES), Some(ORIGINAL_BYTES));

    assert_eq!(made, FileChange::Made);
    assert_eq!(again, FileChange::Unneeded);
    assert_eq!(fs::read(&path).unwrap(), REPLACEMENT_BYTES);
    assert_eq!(fs::read_dir(root.path()).unwrap().count(), 1);
}

#[test]
fn content_that_is_not_accepted_is_neither_replaced_nor_removed() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join(ENTITY_FILE_NAME);
    fs::write(&path, OUTSIDE_BYTES).unwrap();

    let replaced = change(&path, Some(REPLACEMENT_BYTES), Some(ORIGINAL_BYTES));
    let removed = change(&path, None, Some(ORIGINAL_BYTES));
    let created = change(&path, Some(REPLACEMENT_BYTES), None);

    let refused = FileChange::Refused(Some(OUTSIDE_BYTES.to_vec()));
    assert_eq!(
        [replaced, removed, created],
        [refused.clone(), refused.clone(), refused]
    );
    assert_eq!(fs::read(&path).unwrap(), OUTSIDE_BYTES);
    assert_eq!(fs::read_dir(root.path()).unwrap().count(), 1);
}

#[test]
fn a_file_is_created_where_none_is_and_removed_when_accepted() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("nested").join(ENTITY_FILE_NAME);

    let created = change(&path, Some(REPLACEMENT_BYTES), None);
    assert_eq!(fs::read(&path).unwrap(), REPLACEMENT_BYTES);
    let removed = change(&path, None, Some(REPLACEMENT_BYTES));
    let again = change(&path, None, Some(REPLACEMENT_BYTES));

    assert_eq!(
        [created, removed, again],
        [FileChange::Made, FileChange::Made, FileChange::Unneeded]
    );
    assert!(!path.exists());
}

#[test]
fn a_file_deleted_outside_is_not_created_again_over_the_deletion() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join(ENTITY_FILE_NAME);

    let change = change(&path, Some(REPLACEMENT_BYTES), Some(ORIGINAL_BYTES));

    assert_eq!(change, FileChange::Refused(None));
    assert!(!path.exists());
}
