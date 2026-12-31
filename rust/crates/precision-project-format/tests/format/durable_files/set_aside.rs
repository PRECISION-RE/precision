//! What a change finds set aside after a stopped process, and what becomes of each version.

use std::fs;
use std::path::{Path, PathBuf};

use precision_project_format::{
    HeldFileWait, read_recovered_file, remove_leftovers, settle_set_aside,
};
use precision_resource_bounds::ResourceBounds;

use super::constants::{ENTITY_FILE_NAME, ORIGINAL_BYTES, REPLACEMENT_BYTES};

/// Content another program wrote, which no change accepts to lose.
const OUTSIDE_BYTES: &[u8] = b"content written by another program";
/// Content of the name when a second program changed it too.
const THIRD_BYTES: &[u8] = b"content written by a second program";

/// The name of `path` with `suffix`.
fn beside(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(suffix);
    PathBuf::from(name)
}

/// Settles what a change from the original to the replacement set aside.
fn settle(path: &Path) -> Option<PathBuf> {
    settle_set_aside(
        path,
        &ResourceBounds::default(),
        &mut HeldFileWait::default(),
        |found| found == Some(ORIGINAL_BYTES),
        |found| found == Some(REPLACEMENT_BYTES),
    )
    .unwrap()
}

/// An entity file whose name holds `held` and whose change set `aside` aside.
fn stopped(held: Option<&[u8]>, aside: &[u8]) -> (tempfile::TempDir, PathBuf) {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join(ENTITY_FILE_NAME);
    if let Some(held) = held {
        fs::write(&path, held).unwrap();
    }
    fs::write(beside(&path, ".precision-aside"), aside).unwrap();
    (root, path)
}

fn files(root: &Path) -> usize {
    fs::read_dir(root).unwrap().count()
}

/// Only an exchange of names never vacates one: a vacant name beside the backup was emptied afterwards.
#[cfg(any(target_os = "linux", target_os = "android", target_vendor = "apple"))]
#[test]
fn recovery_respects_a_removal_after_an_exchange_of_names() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join(ENTITY_FILE_NAME);
    let exchanged = beside(&path, ".precision-exchanged");
    fs::write(&exchanged, ORIGINAL_BYTES).unwrap();
    assert_eq!(settle(&path), None);
    assert!(!path.exists());
    assert!(!exchanged.exists());

    fs::write(&exchanged, OUTSIDE_BYTES).unwrap();
    let kept = settle(&path).unwrap();
    assert!(!path.exists());
    assert_eq!(fs::read(kept).unwrap(), OUTSIDE_BYTES);
}

#[cfg(unix)]
#[test]
fn a_dangling_displaced_link_is_kept_once_and_stops_blocking_the_next_change() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join(ENTITY_FILE_NAME);
    fs::write(&path, ORIGINAL_BYTES).unwrap();
    for suffix in [
        ".precision-aside",
        ".precision-aside-back",
        ".precision-exchanged",
    ] {
        let link = beside(&path, suffix);
        std::os::unix::fs::symlink("missing", &link).unwrap();
        let kept = settle(&path).unwrap();
        assert_eq!(fs::read_link(kept).unwrap(), Path::new("missing"));
        assert!(!link.is_symlink());
        assert_eq!(settle(&path), None);
        assert_eq!(fs::read(&path).unwrap(), ORIGINAL_BYTES);
    }
}

#[test]
fn a_file_set_aside_from_an_empty_name_goes_back_under_it() {
    for aside in [ORIGINAL_BYTES, OUTSIDE_BYTES] {
        let (root, path) = stopped(None, aside);

        assert_eq!(settle(&path), None);

        assert_eq!(fs::read(&path).unwrap(), aside);
        assert_eq!(files(root.path()), 1);
    }
}

#[test]
fn a_file_set_aside_that_holds_nothing_to_lose_is_removed() {
    for aside in [ORIGINAL_BYTES, REPLACEMENT_BYTES] {
        let (root, path) = stopped(Some(REPLACEMENT_BYTES), aside);

        assert_eq!(settle(&path), None);

        assert_eq!(fs::read(&path).unwrap(), REPLACEMENT_BYTES);
        assert_eq!(files(root.path()), 1);
    }
}

#[test]
fn a_version_set_aside_by_a_stopped_change_takes_its_name_back() {
    let (root, path) = stopped(Some(REPLACEMENT_BYTES), OUTSIDE_BYTES);

    assert_eq!(settle(&path), None);

    assert_eq!(fs::read(&path).unwrap(), OUTSIDE_BYTES);
    assert_eq!(files(root.path()), 1);
}

#[test]
fn a_version_set_aside_stays_beside_a_name_that_holds_yet_another() {
    let (root, path) = stopped(Some(THIRD_BYTES), OUTSIDE_BYTES);

    let first = settle(&path).unwrap();
    fs::write(beside(&path, ".precision-aside"), OUTSIDE_BYTES).unwrap();
    let second = settle(&path).unwrap();

    assert_eq!(first, beside(&path, ".precision-kept"));
    assert_eq!(second, beside(&path, ".precision-kept-2"));
    for kept in [first, second] {
        assert_eq!(fs::read(kept).unwrap(), OUTSIDE_BYTES);
    }
    assert_eq!(fs::read(&path).unwrap(), THIRD_BYTES);
    assert_eq!(files(root.path()), 3);
}

#[test]
fn a_file_set_aside_or_kept_is_never_taken_for_a_leftover() {
    let (root, path) = stopped(None, OUTSIDE_BYTES);
    fs::write(beside(&path, ".precision-aside-back"), OUTSIDE_BYTES).unwrap();
    fs::write(beside(&path, ".precision-kept"), OUTSIDE_BYTES).unwrap();

    assert_eq!(remove_leftovers(root.path()).unwrap(), 0);

    assert_eq!(files(root.path()), 3);
}

#[test]
fn an_interrupted_restoration_frees_its_backup_before_retrying() {
    let (root, path) = stopped(Some(REPLACEMENT_BYTES), OUTSIDE_BYTES);
    fs::write(beside(&path, ".precision-aside-back"), REPLACEMENT_BYTES).unwrap();

    assert_eq!(settle(&path), None);

    assert_eq!(fs::read(&path).unwrap(), OUTSIDE_BYTES);
    assert_eq!(files(root.path()), 1);
    assert_eq!(settle(&path), None);
}

#[test]
fn an_interrupted_restoration_preserves_both_outside_versions_across_retries() {
    let (root, path) = stopped(Some(REPLACEMENT_BYTES), OUTSIDE_BYTES);
    fs::write(beside(&path, ".precision-aside-back"), THIRD_BYTES).unwrap();

    let kept = settle(&path).unwrap();
    assert_eq!(fs::read(&kept).unwrap(), THIRD_BYTES);
    assert_eq!(settle(&path), None);

    assert_eq!(fs::read(&path).unwrap(), OUTSIDE_BYTES);
    assert_eq!(fs::read(&kept).unwrap(), THIRD_BYTES);
    assert_eq!(files(root.path()), 2);
}

#[test]
fn an_unpublished_proposal_distinguishes_a_stopped_move_from_a_later_removal() {
    for published in [true, false] {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join(ENTITY_FILE_NAME);
        let proposal = beside(&path, ".precision-proposed");
        let spare = beside(&path, ".precision-exchanged");
        fs::write(&path, ORIGINAL_BYTES).unwrap();
        fs::write(&proposal, REPLACEMENT_BYTES).unwrap();
        fs::rename(&path, &spare).unwrap();
        if published {
            fs::rename(&proposal, &path).unwrap();
            fs::remove_file(&path).unwrap();
        }

        assert_eq!(settle(&path), None);

        if published {
            assert!(!path.exists());
        } else {
            assert_eq!(fs::read(&path).unwrap(), ORIGINAL_BYTES);
        }
        assert!(!spare.exists());
        assert!(!proposal.exists());
        assert_eq!(settle(&path), None);
    }
}

#[test]
fn a_crash_with_only_hard_links_available_keeps_the_ambiguous_backup() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join(ENTITY_FILE_NAME);
    let spare = beside(&path, ".precision-exchanged");
    fs::create_dir(&spare).unwrap();
    fs::write(spare.join("working"), ORIGINAL_BYTES).unwrap();

    let kept = settle(&path).unwrap();

    assert!(!path.exists());
    assert_eq!(fs::read(kept).unwrap(), ORIGINAL_BYTES);
    assert!(!spare.exists());
    assert_eq!(settle(&path), None);
}

#[test]
fn a_backup_without_its_proposal_is_a_removal_made_after_the_publication() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join(ENTITY_FILE_NAME);
    let exchanged = beside(&path, ".precision-exchanged");
    fs::write(&exchanged, ORIGINAL_BYTES).unwrap();

    assert_eq!(settle(&path), None);

    assert!(!path.exists());
    assert!(!exchanged.exists());
}

#[test]
fn a_restoration_stopped_with_its_name_vacant_is_finished() {
    for source in [".precision-exchanged", ".precision-aside"] {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join(ENTITY_FILE_NAME);
        // The written content left the name, and the version that goes back has not taken it.
        fs::write(beside(&path, ".precision-aside-back"), REPLACEMENT_BYTES).unwrap();
        fs::write(beside(&path, source), OUTSIDE_BYTES).unwrap();

        assert_eq!(settle(&path), None, "{source}");

        assert_eq!(fs::read(&path).unwrap(), OUTSIDE_BYTES, "{source}");
        assert_eq!(files(root.path()), 1);
    }
}

#[test]
fn a_restoration_stopped_over_a_newer_save_gives_the_newest_the_name_and_keeps_both() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join(ENTITY_FILE_NAME);
    fs::write(beside(&path, ".precision-aside-back"), THIRD_BYTES).unwrap();
    fs::write(beside(&path, ".precision-exchanged"), OUTSIDE_BYTES).unwrap();

    let kept = settle(&path).unwrap();

    assert_eq!(fs::read(&path).unwrap(), THIRD_BYTES);
    assert_eq!(fs::read(kept).unwrap(), OUTSIDE_BYTES);
    assert_eq!(files(root.path()), 2);
}

#[test]
fn a_restoration_stopped_before_its_exchange_is_shown_and_finished() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join(ENTITY_FILE_NAME);
    fs::write(&path, REPLACEMENT_BYTES).unwrap();
    fs::write(beside(&path, ".precision-aside-back"), OUTSIDE_BYTES).unwrap();

    let shown = read_recovered_file(
        &path,
        &ResourceBounds::default(),
        &mut HeldFileWait::default(),
        |found| found == Some(ORIGINAL_BYTES),
        |found| found == Some(REPLACEMENT_BYTES),
    )
    .unwrap();

    assert_eq!(shown.as_deref(), Some(OUTSIDE_BYTES));
    assert_eq!(fs::read(&path).unwrap(), REPLACEMENT_BYTES);
    assert_eq!(settle(&path), None);
    assert_eq!(fs::read(&path).unwrap(), OUTSIDE_BYTES);
    assert_eq!(files(root.path()), 1);
}
