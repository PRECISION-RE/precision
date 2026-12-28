//! Changes of a file while another handle holds it, with the sharing modes scanners and indexers use.

use std::fs::{self, File, OpenOptions};
use std::io;
use std::os::windows::fs::OpenOptionsExt;
use std::path::Path;
use std::thread;

use precision_project_format::{FileChangeRefusal, remove_file, remove_leftovers, replace_file};

use super::constants::{
    ENTITY_FILE_NAME, FILE_READ_ATTRIBUTES, GENERIC_READ, HOLD_INSTANT, ORIGINAL_BYTES,
    REPLACEMENT_BYTES, SHARE_NOTHING, SHARE_READ, SHARE_READ_WRITE, SHARE_READ_WRITE_DELETE,
};

/// Sharing modes of a handle that refuses the deletion of what it holds.
const REFUSING_DELETION: [u32; 3] = [SHARE_READ_WRITE, SHARE_READ, SHARE_NOTHING];

/// A handle another program keeps on `path`.
pub(super) fn hold(path: &Path, access: u32, share: u32) -> File {
    OpenOptions::new()
        .access_mode(access)
        .share_mode(share)
        .open(path)
        .unwrap()
}

/// Runs `change` while `held` is open, and closes it an instant later.
fn let_go_after_an_instant<T>(held: File, change: impl FnOnce() -> T) -> T {
    thread::scope(|scope| {
        scope.spawn(move || {
            thread::sleep(HOLD_INSTANT);
            drop(held);
        });
        change()
    })
}

fn names_in(directory: &Path) -> Vec<std::ffi::OsString> {
    fs::read_dir(directory)
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect()
}

#[test]
fn a_replacement_passes_while_a_handle_that_shares_deletion_holds_the_target() {
    for (access, share) in [
        (GENERIC_READ, SHARE_READ_WRITE_DELETE),
        (FILE_READ_ATTRIBUTES, SHARE_NOTHING),
    ] {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join(ENTITY_FILE_NAME);
        fs::write(&path, ORIGINAL_BYTES).unwrap();
        let held = hold(&path, access, share);

        replace_file(&path, REPLACEMENT_BYTES).unwrap();

        assert_eq!(fs::read(&path).unwrap(), REPLACEMENT_BYTES);
        drop(held);
    }
}

#[test]
fn a_replacement_waits_for_a_holder_that_refuses_deletion_for_an_instant() {
    for share in REFUSING_DELETION {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join(ENTITY_FILE_NAME);
        fs::write(&path, ORIGINAL_BYTES).unwrap();
        let held = hold(&path, GENERIC_READ, share);

        let_go_after_an_instant(held, || replace_file(&path, REPLACEMENT_BYTES))
            .unwrap_or_else(|error| panic!("share {share}: {error:?}"));

        assert_eq!(fs::read(&path).unwrap(), REPLACEMENT_BYTES);
        assert_eq!(names_in(root.path()), [ENTITY_FILE_NAME]);
    }
}

#[test]
fn a_removal_waits_for_a_holder_that_refuses_deletion_for_an_instant() {
    for share in REFUSING_DELETION {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join(ENTITY_FILE_NAME);
        fs::write(&path, ORIGINAL_BYTES).unwrap();
        let held = hold(&path, GENERIC_READ, share);

        let_go_after_an_instant(held, || remove_file(&path))
            .unwrap_or_else(|error| panic!("share {share}: {error:?}"));

        assert_eq!(names_in(root.path()), [] as [std::ffi::OsString; 0]);
    }
}

/// The refusal `error` carries, which every change the system denies for good has.
fn refusal(error: &io::Error) -> &FileChangeRefusal {
    FileChangeRefusal::carried_by(error)
        .unwrap_or_else(|| panic!("a typed refusal is required: {error:?}"))
}

#[test]
fn a_replacement_a_holder_denies_for_good_names_the_file_and_leaves_it_as_it_was() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join(ENTITY_FILE_NAME);
    fs::write(&path, ORIGINAL_BYTES).unwrap();
    let held = hold(&path, GENERIC_READ, SHARE_READ);

    let error = replace_file(&path, REPLACEMENT_BYTES).unwrap_err();

    let FileChangeRefusal::HeldOpen {
        path: named,
        source,
    } = refusal(&error)
    else {
        panic!("a holder of the target was required: {error:?}");
    };
    assert_eq!(named.file_name(), path.file_name());
    assert!(source.raw_os_error().is_some());
    assert!(error.to_string().contains("close that program"), "{error}");
    drop(held);
    assert_eq!(fs::read(&path).unwrap(), ORIGINAL_BYTES);
    assert_eq!(names_in(root.path()), [ENTITY_FILE_NAME]);
}

#[test]
fn a_removal_a_holder_denies_for_good_names_the_file_and_keeps_it() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join(ENTITY_FILE_NAME);
    fs::write(&path, ORIGINAL_BYTES).unwrap();
    let held = hold(&path, GENERIC_READ, SHARE_READ);

    let error = remove_file(&path).unwrap_err();

    let FileChangeRefusal::HeldOpen { path: named, .. } = refusal(&error) else {
        panic!("a holder of the file was required: {error:?}");
    };
    assert_eq!(named, &path);
    drop(held);
    assert_eq!(fs::read(&path).unwrap(), ORIGINAL_BYTES);
}

#[test]
fn a_read_only_target_is_refused_by_name() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join(ENTITY_FILE_NAME);
    fs::write(&path, ORIGINAL_BYTES).unwrap();
    let writable = fs::metadata(&path).unwrap().permissions();
    let mut read_only = writable.clone();
    read_only.set_readonly(true);
    fs::set_permissions(&path, read_only).unwrap();

    let error = replace_file(&path, REPLACEMENT_BYTES).unwrap_err();

    fs::set_permissions(&path, writable).unwrap();
    assert!(
        matches!(refusal(&error), FileChangeRefusal::ReadOnly { .. }),
        "{error:?}"
    );
    assert_eq!(fs::read(&path).unwrap(), ORIGINAL_BYTES);
    assert_eq!(names_in(root.path()), [ENTITY_FILE_NAME]);
}

#[test]
fn a_held_leftover_stays_and_does_not_stop_the_removal_of_the_others() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join(".precision-held.tmp");
    fs::write(&path, ORIGINAL_BYTES).unwrap();
    fs::write(root.path().join(".precision-free.tmp"), ORIGINAL_BYTES).unwrap();
    let held = hold(&path, GENERIC_READ, SHARE_READ);

    let removed = remove_leftovers(root.path()).unwrap();

    assert_eq!(removed, 1);
    assert_eq!(names_in(root.path()), [".precision-held.tmp"]);
    drop(held);
    assert_eq!(remove_leftovers(root.path()).unwrap(), 1);
}
