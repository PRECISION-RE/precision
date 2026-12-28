//! Sharing modes and times of the programs that hold files in these tests.

use std::time::Duration;

/// Sharing of a handle that lets others read, write and delete, as a scanning filter opens a file.
pub(super) const SHARE_READ_WRITE_DELETE: u32 = 0x0007;

/// Sharing of a handle that lets others read and write, as an editor commonly does.
pub(super) const SHARE_READ_WRITE: u32 = 0x0003;

/// Sharing of a handle that lets others read only, as a program that reads a file commonly does.
pub(super) const SHARE_READ: u32 = 0x0001;

/// Sharing of a handle that lets others do nothing with the file.
pub(super) const SHARE_NOTHING: u32 = 0;

/// Time a holder keeps its handle before it acts or lets go.
pub(super) const HOLD_INSTANT: Duration = Duration::from_millis(100);

/// Longest time a holder waits for a command to record its entry before the test fails.
pub(super) const RECORDING_LIMIT: Duration = Duration::from_secs(60);
