//! What is not content of a file stays when its content is replaced.

use std::fs;

use precision_project_format::{FileChange, HeldFileWait, change_file_over};
use precision_resource_bounds::ResourceBounds;

use super::constants::{ENTITY_FILE_NAME, ORIGINAL_BYTES, REPLACEMENT_BYTES};

/// Replaces the original content of `path`.
fn replace(path: &std::path::Path) -> FileChange {
    change_file_over(
        path,
        Some(REPLACEMENT_BYTES),
        &ResourceBounds::default(),
        &mut HeldFileWait::default(),
        |found| found == Some(ORIGINAL_BYTES),
    )
    .unwrap()
}

#[cfg(windows)]
#[test]
fn a_replaced_file_keeps_its_named_stream_its_attributes_and_its_creation_time() {
    use std::io::Write;
    use std::os::windows::fs::{MetadataExt, OpenOptionsExt};

    use super::constants::{FILE_ATTRIBUTE_HIDDEN, NAMED_STREAM_SUFFIX, STREAM_BYTES};

    let root = tempfile::tempdir().unwrap();
    let path = root.path().join(ENTITY_FILE_NAME);
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .attributes(FILE_ATTRIBUTE_HIDDEN)
        .open(&path)
        .unwrap();
    file.write_all(ORIGINAL_BYTES).unwrap();
    drop(file);
    let mut stream = path.clone().into_os_string();
    stream.push(NAMED_STREAM_SUFFIX);
    fs::write(&stream, STREAM_BYTES).unwrap();
    let created = fs::metadata(&path).unwrap().creation_time();

    assert_eq!(replace(&path), FileChange::Made);

    let replaced = fs::metadata(&path).unwrap();
    assert_eq!(fs::read(&path).unwrap(), REPLACEMENT_BYTES);
    assert_eq!(fs::read(&stream).unwrap(), STREAM_BYTES);
    assert_ne!(replaced.file_attributes() & FILE_ATTRIBUTE_HIDDEN, 0);
    assert_eq!(replaced.creation_time(), created);
}

#[cfg(unix)]
#[test]
fn a_replaced_file_keeps_its_mode_and_its_extended_attributes() {
    use std::os::unix::fs::PermissionsExt;

    use rustix::fs::{XattrFlags, getxattr, setxattr};

    use super::constants::{KEPT_MODE, STREAM_BYTES, XATTR_NAME};

    let root = tempfile::tempdir().unwrap();
    let path = root.path().join(ENTITY_FILE_NAME);
    fs::write(&path, ORIGINAL_BYTES).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(KEPT_MODE)).unwrap();
    setxattr(&path, XATTR_NAME, STREAM_BYTES, XattrFlags::empty()).unwrap();

    assert_eq!(replace(&path), FileChange::Made);

    assert_eq!(fs::read(&path).unwrap(), REPLACEMENT_BYTES);
    let mode = fs::metadata(&path).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, KEPT_MODE);
    let mut value = [0_u8; 64];
    let length = getxattr(&path, XATTR_NAME, &mut value[..]).unwrap();
    assert_eq!(&value[..length], STREAM_BYTES);
}

#[cfg(windows)]
#[test]
fn a_change_waits_for_a_program_that_locks_the_bytes_of_the_file() {
    use std::thread;

    use super::constants::HOLD_INSTANT;

    let root = tempfile::tempdir().unwrap();
    let path = root.path().join(ENTITY_FILE_NAME);
    fs::write(&path, ORIGINAL_BYTES).unwrap();
    let locked = fs::OpenOptions::new().read(true).open(&path).unwrap();
    locked.lock().unwrap();

    let change = thread::scope(|scope| {
        scope.spawn(move || {
            thread::sleep(HOLD_INSTANT);
            drop(locked);
        });
        replace(&path)
    });

    assert_eq!(change, FileChange::Made);
    assert_eq!(fs::read(&path).unwrap(), REPLACEMENT_BYTES);
}
