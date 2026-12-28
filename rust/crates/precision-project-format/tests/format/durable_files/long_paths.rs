use std::fs;
use std::io;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};

use precision_project_format::replace_file;

use super::constants::{
    DIRECTORY_COMPONENT_UNITS, ENTITY_FILE_NAME, FILE_ATTRIBUTE_TEMPORARY, GENERIC_READ,
    LEGACY_WINDOWS_PATH_UNITS, LONG_TARGET_UNITS, NEAR_LIMIT_TARGET_UNITS, ORIGINAL_BYTES,
    REPLACEMENT_BYTES, SHARE_READ_WRITE_DELETE,
};
use super::held_files::hold;

fn target_at_length(root: &Path, target_units: usize) -> PathBuf {
    let mut directory = root.to_path_buf();
    let directory_units = target_units - ENTITY_FILE_NAME.len() - 1;
    while directory.as_os_str().encode_wide().count() < directory_units {
        let remaining = directory_units - directory.as_os_str().encode_wide().count();
        let component_units = remaining
            .saturating_sub(1)
            .clamp(1, DIRECTORY_COMPONENT_UNITS);
        directory.push("d".repeat(component_units));
    }
    directory.join(ENTITY_FILE_NAME)
}

fn assert_atomic_replacement(target_units: usize) {
    let root = tempfile::tempdir().unwrap();
    let path = target_at_length(root.path(), target_units);
    let actual_units = path.as_os_str().encode_wide().count();
    if target_units < LEGACY_WINDOWS_PATH_UNITS {
        assert!(actual_units < LEGACY_WINDOWS_PATH_UNITS);
    } else {
        assert!(actual_units > LEGACY_WINDOWS_PATH_UNITS);
    }
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    replace_file(&path, ORIGINAL_BYTES).unwrap();
    let original = root.path().join("retained-object");
    fs::hard_link(&path, &original).unwrap();

    replace_file(&path, REPLACEMENT_BYTES).unwrap();

    assert_eq!(fs::read(&path).unwrap(), REPLACEMENT_BYTES);
    assert_eq!(fs::read(&original).unwrap(), ORIGINAL_BYTES);
    assert_eq!(
        fs::metadata(&path).unwrap().file_attributes() & FILE_ATTRIBUTE_TEMPORARY,
        0
    );
    let entries: Vec<_> = fs::read_dir(path.parent().unwrap())
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert_eq!(entries, [std::ffi::OsString::from(ENTITY_FILE_NAME)]);
}

#[test]
fn legacy_length_target_replaces_with_a_long_temporary_sibling() {
    assert_atomic_replacement(NEAR_LIMIT_TARGET_UNITS);
}

#[test]
fn target_beyond_the_legacy_windows_path_budget_replaces_atomically() {
    assert_atomic_replacement(LONG_TARGET_UNITS);
}

#[test]
fn a_held_target_beyond_the_legacy_windows_path_budget_is_replaced() {
    let root = tempfile::tempdir().unwrap();
    let path = target_at_length(root.path(), LONG_TARGET_UNITS);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    replace_file(&path, ORIGINAL_BYTES).unwrap();
    let held = hold(&path, GENERIC_READ, SHARE_READ_WRITE_DELETE);

    replace_file(&path, REPLACEMENT_BYTES).unwrap();

    assert_eq!(fs::read(&path).unwrap(), REPLACEMENT_BYTES);
    drop(held);
}

#[test]
fn failed_long_path_publication_preserves_the_target_and_native_error() {
    let root = tempfile::tempdir().unwrap();
    let path = target_at_length(root.path(), LONG_TARGET_UNITS);
    fs::create_dir_all(&path).unwrap();
    let retained = path.join("retained");
    fs::write(&retained, ORIGINAL_BYTES).unwrap();

    let error = replace_file(&path, REPLACEMENT_BYTES).unwrap_err();

    assert!(error.raw_os_error().is_some());
    assert_ne!(error.kind(), io::ErrorKind::NotFound);
    assert_eq!(fs::read(&retained).unwrap(), ORIGINAL_BYTES);
    assert!(path.as_os_str().encode_wide().count() > LEGACY_WINDOWS_PATH_UNITS);
    let entries: Vec<_> = fs::read_dir(path.parent().unwrap())
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert_eq!(entries, [std::ffi::OsString::from(ENTITY_FILE_NAME)]);
}

#[test]
fn a_path_without_a_file_name_reports_invalid_input() {
    let root = tempfile::tempdir().unwrap();
    let error = replace_file(&root.path().join(".."), REPLACEMENT_BYTES).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
}
