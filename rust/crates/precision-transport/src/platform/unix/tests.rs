use std::fs;
use std::os::unix::fs::{MetadataExt, PermissionsExt, symlink};

use super::{prepare_directory, verify_directory};
use crate::constants::OWNER_ONLY_DIRECTORY_MODE;
use crate::error::TransportError;

const SHARED_MODE: u32 = 0o755;
const PERMISSION_BITS: u32 = 0o777;

#[test]
fn private_directories_are_created_for_the_owner_without_relying_on_the_process_mask() {
    let base = tempfile::tempdir().unwrap();
    let root = base.path().join("precision");
    let directory = root.join("endpoints").join("project");
    prepare_directory(&directory, Some(&root)).unwrap();
    verify_directory(&directory, Some(&root)).unwrap();
    for level in [&root, &root.join("endpoints"), &directory] {
        assert_eq!(
            level.metadata().unwrap().mode() & PERMISSION_BITS,
            OWNER_ONLY_DIRECTORY_MODE
        );
    }
}

#[test]
fn neither_side_trusts_or_repairs_a_shared_directory_before_inspecting_its_children() {
    let base = tempfile::tempdir().unwrap();
    let root = base.path().join("precision");
    let directory = root.join("endpoints").join("project");
    fs::create_dir(&root).unwrap();
    fs::set_permissions(&root, fs::Permissions::from_mode(SHARED_MODE)).unwrap();
    for check in [verify_directory, prepare_directory] {
        let refused = check(&directory, Some(&root));
        assert!(
            matches!(&refused, Err(TransportError::DirectoryNotPrivate { path }) if *path == root),
            "{refused:?}"
        );
    }
    assert!(!root.join("endpoints").exists());
    assert_eq!(
        root.metadata().unwrap().mode() & PERMISSION_BITS,
        SHARED_MODE
    );
}

#[test]
fn a_link_to_a_private_directory_is_not_a_private_level() {
    let base = tempfile::tempdir().unwrap();
    let root = base.path().join("precision");
    let other = base.path().join("other");
    prepare_directory(&other, None).unwrap();
    symlink(&other, &root).unwrap();
    let directory = root.join("endpoints").join("project");
    for check in [verify_directory, prepare_directory] {
        let refused = check(&directory, Some(&root));
        assert!(
            matches!(&refused, Err(TransportError::DirectoryNotPrivate { path }) if *path == root),
            "{refused:?}"
        );
    }
    assert!(!other.join("endpoints").exists());
}
