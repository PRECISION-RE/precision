//! A checkpoint interrupted at each cut point leaves a repository git finds sound, and recovery finishes it.

use std::sync::Arc;

use precision_cut_points::CutAt;
use precision_version_control::{VersionControl, VersionControlError};
use precision_version_control_gix::GixVersionControl;
use precision_version_control_gix::constants::{
    CHECKPOINT_OBJECTS_WRITTEN, CHECKPOINT_REF_MOVED_BEFORE_FLUSH,
};

use crate::common::{TestRepository, populate};

fn cut_at(repository: &TestRepository, hook: &Arc<CutAt>) -> GixVersionControl {
    GixVersionControl::open(repository.root())
        .unwrap()
        .with_cut_hook(hook.clone())
}

#[test]
fn a_crash_after_the_objects_are_written_leaves_no_reference_moved() {
    isolate!();
    let repository = TestRepository::new();
    populate(&repository);
    let hook = Arc::new(CutAt::new(CHECKPOINT_OBJECTS_WRITTEN));
    let connector = cut_at(&repository, &hook);

    let error = connector
        .write_checkpoint(&repository.request())
        .unwrap_err();

    assert!(matches!(
        error,
        VersionControlError::Interrupted { ref point } if point == "checkpoint-objects-written"
    ));
    assert_eq!(hook.hits(), 1);
    assert_eq!(connector.tip().unwrap(), None);
    let fsck = repository.git(&["fsck", "--full"]);
    assert!(
        fsck.status.success(),
        "unreferenced objects are not an error"
    );
}

#[test]
fn a_checkpoint_made_after_such_a_crash_succeeds() {
    isolate!();
    let repository = TestRepository::new();
    populate(&repository);
    let hook = Arc::new(CutAt::new(CHECKPOINT_OBJECTS_WRITTEN));
    cut_at(&repository, &hook)
        .write_checkpoint(&repository.request())
        .unwrap_err();

    let reopened = GixVersionControl::open(repository.root()).unwrap();
    let written = reopened.write_checkpoint(&repository.request()).unwrap();
    reopened.validate_checkpoint(&written).unwrap();
    reopened.advance(&written).unwrap();

    repository.assert_sound_and_clean();
}

#[test]
fn a_crash_after_the_branch_moved_and_before_the_flush_is_finished_by_repeating_the_advance() {
    isolate!();
    let repository = TestRepository::new();
    populate(&repository);
    let hook = Arc::new(CutAt::new(CHECKPOINT_REF_MOVED_BEFORE_FLUSH));
    let connector = cut_at(&repository, &hook);
    let written = connector.write_checkpoint(&repository.request()).unwrap();
    connector.validate_checkpoint(&written).unwrap();

    let error = connector.advance(&written).unwrap_err();

    assert!(matches!(
        error,
        VersionControlError::Interrupted { ref point } if point == "checkpoint-ref-moved-before-flush"
    ));
    let reopened = GixVersionControl::open(repository.root()).unwrap();
    let tip = reopened.tip().unwrap().expect("the branch moved");
    assert_eq!(&tip, written.commit());
    let described = reopened.describe_checkpoint(&tip).unwrap();
    reopened.validate_checkpoint(&described).unwrap();
    reopened.advance(&described).unwrap();
    repository.assert_sound_and_clean();
}

#[test]
fn the_cut_fires_once_and_later_runs_pass() {
    isolate!();
    let repository = TestRepository::new();
    populate(&repository);
    let hook = Arc::new(CutAt::new(CHECKPOINT_OBJECTS_WRITTEN));
    let connector = cut_at(&repository, &hook);

    connector
        .write_checkpoint(&repository.request())
        .unwrap_err();
    let second = connector.write_checkpoint(&repository.request());

    assert!(second.is_ok());
}
