//! How each system opens one entry of a held folder without following it.

use std::io;

#[cfg(unix)]
mod unix;
#[cfg(windows)]
mod windows;

#[cfg(unix)]
pub(crate) use unix::{open_entry_file, open_entry_folder, open_root};
#[cfg(windows)]
pub(crate) use windows::{open_entry_file, open_entry_folder, open_root};

/// Why the entry of a name was not opened.
pub(crate) enum Refused {
    /// A link, to a folder or to a file.
    Link { folder: bool },
    /// The answer of the system.
    System(io::Error),
}

impl From<io::Error> for Refused {
    fn from(error: io::Error) -> Self {
        Self::System(error)
    }
}
