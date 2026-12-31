//! The time a command may still wait for the programs that hold its files.

#[cfg(windows)]
use std::time::Duration;

#[cfg(windows)]
use crate::constants::HELD_FILE_WAIT_LIMIT;

/// The time one command may still wait for programs that hold the files it reads and changes.
///
/// A command makes one value and passes it to every file it touches, so the wait is bounded for the whole command.
/// Only the time during which a file is refused is counted.
#[derive(Debug)]
#[cfg_attr(not(windows), derive(Default))]
pub struct HeldFileWait {
    #[cfg(windows)]
    remaining: Duration,
}

#[cfg(windows)]
impl Default for HeldFileWait {
    fn default() -> Self {
        Self {
            remaining: HELD_FILE_WAIT_LIMIT,
        }
    }
}

impl HeldFileWait {
    /// No time at all: a held file is refused at its first attempt.
    ///
    /// For a writer that comes back on its own.
    #[must_use]
    pub const fn spent() -> Self {
        Self {
            #[cfg(windows)]
            remaining: Duration::ZERO,
        }
    }
}

#[cfg(windows)]
impl HeldFileWait {
    /// The time left to wait.
    pub(super) const fn remaining(&self) -> Duration {
        self.remaining
    }

    /// Takes `waited` from the time left.
    pub(super) const fn spend(&mut self, waited: Duration) {
        self.remaining = self.remaining.saturating_sub(waited);
    }
}
