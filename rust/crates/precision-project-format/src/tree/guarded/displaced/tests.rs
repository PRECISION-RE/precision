use std::fs;
use std::io;

use precision_resource_bounds::ResourceBounds;

use super::super::change::settle_set_aside;
use super::super::rename::publish_private;
use super::super::set_aside::aside_of;
use super::Displaced;
use crate::constants::DISPLACED_LINK_PROBE;
use crate::tree::held_file_wait::HeldFileWait;

#[test]
fn a_stopped_link_check_cannot_undo_a_later_removal() {
    for (bytes, expect_kept) in [
        (b"original".as_slice(), false),
        (b"new save".as_slice(), true),
    ] {
        let root = tempfile::tempdir().unwrap();
        let target = root.path().join("working");
        let spare = aside_of(&target);
        fs::write(&target, bytes).unwrap();
        fs::create_dir(&spare).unwrap();
        fs::hard_link(&target, spare.join(DISPLACED_LINK_PROBE)).unwrap();
        fs::remove_file(&target).unwrap();

        let kept = settle_set_aside(
            &target,
            &ResourceBounds::default(),
            &mut HeldFileWait::default(),
            |content| content == Some(b"original"),
            |content| content == Some(b"replacement"),
        )
        .unwrap();
        assert_eq!(kept.is_some(), expect_kept);
        if let Some(saved) = kept {
            assert_eq!(fs::read(saved).unwrap(), bytes);
        }
        assert!(!target.exists());
        assert!(!spare.exists());
    }
}

#[test]
fn a_reserved_move_recovers_a_save_after_interruption_at_a_vacant_name() {
    let root = tempfile::tempdir().unwrap();
    let target = root.path().join("working");
    let spare = aside_of(&target);
    fs::write(&target, b"saved").unwrap();
    let displaced = Displaced::reserve_and_take(&target, &spare).unwrap();
    assert_eq!(fs::read(displaced.path()).unwrap(), b"saved");
    drop(displaced);
    assert!(!target.exists());

    let kept = settle_set_aside(
        &target,
        &ResourceBounds::default(),
        &mut HeldFileWait::default(),
        |bytes| bytes == Some(b"original"),
        |bytes| bytes == Some(b"replacement"),
    )
    .unwrap();
    assert!(kept.is_none());
    assert_eq!(fs::read(target).unwrap(), b"saved");
    assert!(!spare.exists());
}

#[test]
fn a_reserved_move_never_replaces_a_second_save_or_an_occupied_spare() {
    let root = tempfile::tempdir().unwrap();
    let target = root.path().join("working");
    let spare = aside_of(&target);
    fs::write(&target, b"first").unwrap();
    let displaced = Displaced::reserve_and_take(&target, &spare).unwrap();
    fs::write(&target, b"second").unwrap();
    let result = Displaced::reserve_and_take(&target, &spare);
    assert!(matches!(result, Err(error) if error.kind() == io::ErrorKind::AlreadyExists));
    let refused = publish_private(displaced.path(), &target).unwrap_err();
    assert_eq!(refused.kind(), io::ErrorKind::AlreadyExists);
    assert_eq!(fs::read(&target).unwrap(), b"second");
    assert_eq!(fs::read(displaced.path()).unwrap(), b"first");
}
