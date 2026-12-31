use std::io;
use std::path::{Path, PathBuf};

use thiserror::Error;

/// A version of another program that could not take its name back, and where it stays until it can.
#[derive(Debug, Error)]
#[error(
    "a version another program saved stays beside the file as {} until it can take the name back",
    .kept.file_name().unwrap_or(.kept.as_os_str()).display()
)]
pub struct RestorationRefused {
    /// The spare name that holds the version.
    pub kept: PathBuf,
    /// Why the name could not be given back.
    #[source]
    pub source: io::Error,
}

impl RestorationRefused {
    /// The failure `source` of a restoration from `kept`, under the same kind.
    pub(crate) fn wrap(kept: &Path, source: io::Error) -> io::Error {
        io::Error::new(
            source.kind(),
            Self {
                kept: kept.to_path_buf(),
                source,
            },
        )
    }
}
