//! A working file displaced during publication, including on file systems without exclusive rename.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use super::rename::move_without_replacing;
use crate::constants::{DISPLACED_FILE_NAME, DISPLACED_LINK_PROBE};

/// The displaced file stays at a known name until its bytes have been judged.
/// Without an exclusive rename the reserved name is a directory and the file is inside it.
pub(super) struct Displaced {
    path: PathBuf,
    directory: Option<PathBuf>,
}

impl Displaced {
    /// A native exchange or exclusive move placed the file directly under the spare name.
    pub(super) fn direct(path: &Path) -> Self {
        Self {
            path: path.to_owned(),
            directory: None,
        }
    }

    /// Interprets a backup left by an interrupted move without following a symbolic link.
    pub(super) fn existing(spare: &Path) -> io::Result<Self> {
        if Self::is_reserved(spare)? {
            Ok(Self::reserved(spare))
        } else {
            Ok(Self::direct(spare))
        }
    }

    /// The backup file to inspect. Reading a reservation must not acquire its cleanup guard.
    pub(super) fn inspection_path(spare: &Path) -> io::Result<PathBuf> {
        if Self::is_reserved(spare)? {
            Ok(spare.join(DISPLACED_FILE_NAME))
        } else {
            Ok(spare.to_owned())
        }
    }

    fn is_reserved(spare: &Path) -> io::Result<bool> {
        match spare.symlink_metadata() {
            Ok(entry) => Ok(entry.is_dir()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
            Err(error) => Err(error),
        }
    }

    /// Moves a working name in one step. No separate unlink can erase a new save.
    pub(super) fn take(target: &Path, spare: &Path) -> io::Result<Self> {
        match move_without_replacing(target, spare) {
            Ok(()) => Ok(Self::direct(spare)),
            Err(error) if error.kind() == io::ErrorKind::Unsupported => {
                Self::reserve_and_take(target, spare)
            }
            Err(error) => Err(error),
        }
    }

    fn reserved(spare: &Path) -> Self {
        Self {
            path: spare.join(DISPLACED_FILE_NAME),
            directory: Some(spare.to_owned()),
        }
    }

    /// A reserved directory is needed only where an exclusive move is unavailable.
    pub(super) const fn uses_directory(&self) -> bool {
        self.directory.is_some()
    }

    /// A probe left by a crash precedes the move. Never restore it to a vacant name.
    pub(super) fn probe(&self) -> Option<PathBuf> {
        self.directory
            .as_ref()
            .map(|directory| directory.join(DISPLACED_LINK_PROBE))
    }

    /// Reserve a fresh directory, so an ordinary rename never targets a shared working name.
    /// Check that the file can be linked back before vacating its name. Only the private probe
    /// is unlinked. After an interruption either the original or the reserved file remains.
    fn reserve_and_take(target: &Path, spare: &Path) -> io::Result<Self> {
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;

            fs::DirBuilder::new()
                .mode(crate::constants::RESERVATION_MODE)
                .create(spare)?;
        }
        #[cfg(not(unix))]
        fs::create_dir(spare)?;
        let slot = Self::reserved(spare);
        let probe = spare.join(DISPLACED_LINK_PROBE);
        fs::hard_link(target, &probe)?;
        fs::remove_file(probe)?;
        fs::rename(target, slot.path())?;
        Ok(slot)
    }

    /// The actual file, independent of how its name was reserved.
    pub(super) fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for Displaced {
    fn drop(&mut self) {
        // An interrupted move still owns the file. Only an empty reservation may be removed.
        if let Some(directory) = &self.directory
            && let Err(error) = fs::remove_dir(directory)
            && !matches!(
                error.kind(),
                io::ErrorKind::NotFound | io::ErrorKind::DirectoryNotEmpty
            )
        {
            tracing::warn!(directory = %directory.display(), %error, "a reserved directory remains");
        }
    }
}

#[cfg(test)]
mod tests;
