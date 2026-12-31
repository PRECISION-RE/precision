use std::io;
use std::path::PathBuf;

use precision_no_follow::LinkRefused;
use thiserror::Error;

use super::read_error::ReadError;
use crate::manifest::ManifestError;

/// Failure to read the project tree as a whole; a refused entity file is reported beside the import instead.
#[derive(Debug, Error)]
pub enum TreeError {
    /// The project directory, a directory of it or the manifest is a link.
    #[error("a file of the project tree is not read through a link")]
    Linked(#[source] LinkRefused),
    /// The project has no manifest.
    #[error("the project has no manifest at {path}")]
    MissingManifest {
        /// Path the manifest was expected at.
        path: PathBuf,
    },
    /// The manifest cannot be read.
    #[error("the manifest {path} cannot be read")]
    ManifestRead {
        /// Path of the manifest.
        path: PathBuf,
        /// Why it cannot be read.
        #[source]
        source: ReadError,
    },
    /// The manifest is refused.
    #[error("the manifest {path} is refused")]
    Manifest {
        /// Path of the manifest.
        path: PathBuf,
        /// Why it is refused.
        #[source]
        source: ManifestError,
    },
    /// A directory of the tree cannot be listed.
    #[error("the directory {path} cannot be listed")]
    Directory {
        /// Path of the directory.
        path: PathBuf,
        /// Why it cannot be listed.
        #[source]
        source: io::Error,
    },
}
