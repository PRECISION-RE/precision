use std::io;

use thiserror::Error;

use super::read_error::ReadError;

/// Why a guarded change of a file failed.
#[derive(Debug, Error)]
pub enum FileChangeError {
    /// The target or a displaced file could not be read. An unchecked backup remains available for recovery.
    #[error("what the file holds could not be read")]
    Read(#[from] ReadError),
    /// The file could not be changed.
    ///
    /// A change that Windows denies carries a [`FileChangeRefusal`](super::FileChangeRefusal).
    /// A version that could not take its name back adds a [`RestorationRefused`](super::RestorationRefused),
    /// also when what stopped it is a read.
    #[error("the file could not be changed")]
    Change(#[from] io::Error),
}
