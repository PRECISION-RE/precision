use std::io;
use std::path::PathBuf;

use thiserror::Error;

use super::LinkRefused;

/// Why a file or a folder below the named folder was not reached.
#[derive(Debug, Error)]
pub enum LookError {
    /// A link stands on the way.
    #[error("a link stands on the way")]
    Linked(#[source] LinkRefused),
    /// The system did not let the way be looked at.
    #[error("{} could not be looked at", .path.display())]
    Io {
        /// Where the look stopped.
        path: PathBuf,
        /// What the system answered.
        #[source]
        source: io::Error,
    },
}

impl LookError {
    pub(crate) fn io(path: PathBuf) -> impl FnOnce(io::Error) -> Self {
        move |source| Self::Io { path, source }
    }
}

/// For a caller that carries errors of the system only: the refusal travels inside.
impl From<LookError> for io::Error {
    fn from(error: LookError) -> Self {
        match error {
            LookError::Linked(refused) => refused.into(),
            LookError::Io { source, .. } => source,
        }
    }
}
