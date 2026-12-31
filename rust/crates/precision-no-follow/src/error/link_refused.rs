use std::error::Error as StdError;
use std::io;
use std::path::{Path, PathBuf};

use thiserror::Error;

/// A link stands where a file or a folder of the project belongs.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("{} is a link, and nothing of a project is reached through one", .path.display())]
pub struct LinkRefused {
    root: PathBuf,
    path: PathBuf,
    folder: bool,
}

impl LinkRefused {
    pub(crate) fn new(root: &Path, path: PathBuf, folder: bool) -> Self {
        Self {
            root: root.to_path_buf(),
            path,
            folder,
        }
    }

    /// The folder the look started at.
    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// The link itself.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Whether the system holds it as a link to a folder.
    /// Only Windows tells the two apart.
    #[must_use]
    pub const fn is_folder(&self) -> bool {
        self.folder
    }

    /// The refusal carried by an error of [`open_file`](crate::open_file).
    #[must_use]
    pub fn carried_by(error: &io::Error) -> Option<&Self> {
        error.get_ref()?.downcast_ref()
    }

    /// The refusal in the chain of causes of `error`, one that an [`io::Error`] carries included.
    #[must_use]
    pub fn found_in<'error>(error: &'error (dyn StdError + 'static)) -> Option<&'error Self> {
        std::iter::successors(Some(error), |&cause| cause.source()).find_map(|cause| {
            cause
                .downcast_ref::<Self>()
                .or_else(|| cause.downcast_ref::<io::Error>().and_then(Self::carried_by))
        })
    }
}

impl From<LinkRefused> for io::Error {
    fn from(refused: LinkRefused) -> Self {
        Self::new(io::ErrorKind::InvalidInput, refused)
    }
}
