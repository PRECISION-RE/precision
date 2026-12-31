use std::io;
use std::path::PathBuf;

use thiserror::Error;

/// Why Windows refused to replace or remove a file, after the wait for a program that holds it.
///
/// Travels inside the [`io::Error`] of [`replace_file`](crate::replace_file), [`remove_file`](crate::remove_file)
/// and [`remove_leftovers`](crate::remove_leftovers).
/// [`FileChangeRefusal::carried_by`] reads it back.
#[derive(Debug, Error)]
pub enum FileChangeRefusal {
    /// A program keeps the file open and does not share its deletion.
    #[error("another program holds {path} open and forbids its change; close that program")]
    HeldOpen {
        /// The held file.
        path: PathBuf,
        /// The refusal of the system.
        #[source]
        source: io::Error,
    },
    /// The read-only attribute forbids the replacement.
    #[error("{path} is marked read-only; clear that attribute")]
    ReadOnly {
        /// The read-only file.
        path: PathBuf,
        /// The refusal of the system.
        #[source]
        source: io::Error,
    },
    /// The owner and the access rights of the file cannot be given to the file that would take its place.
    #[error(
        "{path} is not replaced, since the file that would take its place cannot be given its owner and access \
         rights; check the rights of this account on the file and its directory"
    )]
    RightsNotCarried {
        /// The file that stays as it was.
        path: PathBuf,
        /// What the system refused.
        #[source]
        source: io::Error,
    },
    /// The system denies the change of a file that no program holds and that is not read-only.
    #[error(
        "the system denies the change of {path}; check the rights of this account on it and its directory"
    )]
    Denied {
        /// The file that stays as it was.
        path: PathBuf,
        /// The refusal of the system.
        #[source]
        source: io::Error,
    },
}

impl FileChangeRefusal {
    /// The refusal `error` carries, `None` for an error of another kind.
    #[must_use]
    pub fn carried_by(error: &io::Error) -> Option<&Self> {
        error.get_ref().and_then(|cause| cause.downcast_ref())
    }
}
