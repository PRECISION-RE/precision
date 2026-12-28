//! The handles other programs keep on the files of a project.

use std::fs::{File, OpenOptions};
use std::os::windows::fs::OpenOptionsExt;
use std::path::Path;
use std::thread;
use std::time::Instant;

use precision_journal::Sequence;

use super::constants::{HOLD_INSTANT, RECORDING_LIMIT};
use crate::common::Project;

/// A handle that reads `path` and lets others use it as `share` says.
pub(super) fn reader(path: &Path, share: u32) -> File {
    OpenOptions::new()
        .read(true)
        .share_mode(share)
        .open(path)
        .unwrap()
}

/// A handle that reads and writes `path` and lets others use it as `share` says.
pub(super) fn writer(path: &Path, share: u32) -> File {
    OpenOptions::new()
        .read(true)
        .write(true)
        .share_mode(share)
        .open(path)
        .unwrap()
}

/// Returns an instant after the journal holds the entry `sequence`.
pub(super) fn wait_until_recorded(project: &Project, sequence: Sequence) {
    let started = Instant::now();
    while project.journal.last_sequence().unwrap() < sequence {
        assert!(
            started.elapsed() < RECORDING_LIMIT,
            "the entry {sequence} is not recorded"
        );
        thread::yield_now();
    }
    thread::sleep(HOLD_INSTANT);
}
