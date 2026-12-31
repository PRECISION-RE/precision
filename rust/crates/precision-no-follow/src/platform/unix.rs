//! Each entry is opened relative to the handle of its folder, so that the way cannot change under the call.

use std::ffi::OsStr;
use std::fs::File;
use std::io;
use std::path::Path;

use rustix::fs::{AtFlags, CWD, FileType, Mode, OFlags, openat, statat};

use super::Refused;

/// A folder that is only passed through needs no permission to be listed.
#[cfg(any(target_os = "linux", target_os = "android"))]
const PASS_THROUGH: OFlags = OFlags::PATH;

/// The systems without such a handle open the folder for reading.
#[cfg(not(any(target_os = "linux", target_os = "android")))]
const PASS_THROUGH: OFlags = OFlags::RDONLY;

/// The folder the user named, its own links followed.
pub(crate) fn open_root(path: &Path) -> io::Result<File> {
    let flags = PASS_THROUGH | OFlags::DIRECTORY | OFlags::CLOEXEC;
    Ok(File::from(openat(CWD, path, flags, Mode::empty())?))
}

pub(crate) fn open_entry_folder(
    folder: &File,
    _path: &Path,
    name: &OsStr,
) -> Result<File, Refused> {
    let flags = PASS_THROUGH | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC;
    openat(folder, name, flags, Mode::empty())
        .map(File::from)
        .map_err(|error| refusal(folder, name, error.into()))
}

pub(crate) fn open_entry_file(folder: &File, _path: &Path, name: &OsStr) -> Result<File, Refused> {
    // A pipe under the name of a file must not hold the call.
    let flags = OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC;
    openat(folder, name, flags, Mode::empty())
        .map(File::from)
        .map_err(|error| refusal(folder, name, error.into()))
}

/// The systems answer a link with more than one code, so the entry itself is asked.
fn refusal(folder: &File, name: &OsStr, error: io::Error) -> Refused {
    match statat(folder, name, AtFlags::SYMLINK_NOFOLLOW) {
        Ok(entry) if FileType::from_raw_mode(entry.st_mode) == FileType::Symlink => {
            Refused::Link { folder: false }
        }
        _ => Refused::System(error),
    }
}
