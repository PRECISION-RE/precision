use std::time::SystemTimeError;

use thiserror::Error;

/// Why the time of a task cannot be written as text.
#[derive(Debug, Error)]
pub enum TaskTimeError {
    /// The instant is before the Unix epoch.
    #[error("the instant is before the Unix epoch")]
    BeforeEpoch(#[from] SystemTimeError),
    /// The instant is beyond the dates the calendar library represents.
    #[error("the instant is beyond the dates the calendar represents")]
    OutOfRange(#[from] jiff::Error),
}
