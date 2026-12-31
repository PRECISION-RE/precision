use std::cell::Cell;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use tempfile::{Builder, TempPath};

use super::held_file::{is_denial, refusal, wait_out_holders};
use super::held_file_wait::HeldFileWait;
#[cfg(unix)]
use crate::constants::STAGED_FILE_MODE;
use crate::constants::{TEMPORARY_FILE_PREFIX, TEMPORARY_FILE_SUFFIX};

/// Atomically replaces a file after synchronizing its new contents.
///
/// Parent directories are created before writing the temporary sibling.
/// The directory is synchronized after publication where supported.
/// Interrupted writes may leave temporary files for [`remove_leftovers`].
/// On Windows, a handle that shares deletion does not deny the replacement.
/// A program that holds the file without sharing it is waited for, then refused by name.
///
/// # Errors
///
/// Returns the I/O error from the failed preparation, write, publication or directory synchronization.
/// A publication Windows denies carries a [`FileChangeRefusal`](super::FileChangeRefusal).
/// A directory synchronization failure can occur after publication.
/// Windows rejects a path without a final file name as invalid input.
pub fn replace_file(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let path = native_target(path)?;
    let mut staged = stage(&path, bytes)?;
    let staged_path = Cell::new(Some(staged.to_path_buf()));
    // The standard rename also replaces a file held by a handle that shares deletion, which `MoveFileExW` denies.
    wait_out_holders(
        &path,
        &staged_path,
        true,
        &mut HeldFileWait::default(),
        || fs::rename(&staged, &path),
    )?;
    staged.disable_cleanup(true);
    sync_directory(directory_of(&path))
}

/// The path under which `path` is replaced, after its parent directories are created.
///
/// Windows takes the canonical directory, which admits a path of any length.
pub(super) fn native_target(path: &Path) -> io::Result<PathBuf> {
    let directory = directory_of(path);
    fs::create_dir_all(directory)?;
    #[cfg(windows)]
    {
        let name = path.file_name().ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "the replacement path has no file name",
            )
        })?;
        Ok(fs::canonicalize(directory)?.join(name))
    }
    #[cfg(not(windows))]
    {
        Ok(path.to_path_buf())
    }
}

/// The path under which an existing `path` is reached, without creating anything.
///
/// Windows takes the canonical directory, which admits a path of any length.
pub(super) fn existing_target(path: &Path) -> io::Result<PathBuf> {
    match path.file_name() {
        None => Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "the working path has no file name",
        )),
        #[cfg(windows)]
        Some(name) => match fs::canonicalize(directory_of(path)) {
            Ok(directory) => Ok(directory.join(name)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(path.to_path_buf()),
            Err(error) => Err(error),
        },
        #[cfg(not(windows))]
        Some(_) => Ok(path.to_path_buf()),
    }
}

/// The temporary sibling of `target`, holding `bytes` flushed to the disk and closed.
pub(super) fn stage(target: &Path, bytes: &[u8]) -> io::Result<TempPath> {
    let mut staged = temporary().make_in(directory_of(target), create_staged)?;
    staged.write_all(bytes)?;
    staged.as_file().sync_all()?;
    Ok(staged.into_temp_path())
}

/// Names that [`remove_leftovers`] takes away when a stopped process leaves one.
pub(super) fn temporary() -> Builder<'static, 'static> {
    let mut names = Builder::new();
    names
        .prefix(TEMPORARY_FILE_PREFIX)
        .suffix(TEMPORARY_FILE_SUFFIX);
    names
}

/// Creates the temporary sibling of a replacement as an ordinary file, without the temporary attribute of Windows.
pub(super) fn create_staged(candidate: &Path) -> io::Result<fs::File> {
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, STAGED_FILE_MODE);
    options.open(candidate)
}

/// Removes the file at `path` and flushes its directory; a file that does not exist is already removed.
///
/// On Windows, a program that holds the file without sharing its deletion is waited for, then refused by name.
///
/// # Errors
///
/// The error of the operating system when the removal fails, carrying a
/// [`FileChangeRefusal`](super::FileChangeRefusal) when Windows denies it.
pub fn remove_file(path: &Path) -> io::Result<()> {
    let mut wait = HeldFileWait::default();
    match wait_out_holders(path, &Cell::default(), false, &mut wait, || {
        fs::remove_file(path)
    }) {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error),
    }
    sync_directory(directory_of(path))
}

/// The directory that holds `path`; the current directory for a bare file name, whose parent is the empty path.
pub(super) fn directory_of(path: &Path) -> &Path {
    match path.parent() {
        Some(directory) if !directory.as_os_str().is_empty() => directory,
        Some(_) | None => Path::new("."),
    }
}

/// Removes the temporary files a crash left in `directory` and in the directories below it; returns how many.
///
/// A leftover that Windows refuses to remove stays for a later call, with a warning that names the cause.
/// It is neither waited for nor counted, so it never keeps a project from opening.
///
/// # Errors
///
/// The error of the operating system when a directory cannot be listed or a file removed.
pub fn remove_leftovers(directory: &Path) -> io::Result<usize> {
    let mut removed = 0;
    let listing = match fs::read_dir(directory) {
        Ok(listing) => listing,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(0),
        Err(error) => return Err(error),
    };
    for entry in listing {
        let entry = entry?;
        let kind = entry.file_type()?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if kind.is_dir() {
            removed += remove_leftovers(&entry.path())?;
        } else if kind.is_file()
            && name.starts_with(TEMPORARY_FILE_PREFIX)
            && name.ends_with(TEMPORARY_FILE_SUFFIX)
        {
            let leftover = entry.path();
            match fs::remove_file(&leftover) {
                Ok(()) => removed += 1,
                Err(error) if is_denial(&leftover, &error) => {
                    let cause = refusal(&leftover, None, false, error);
                    tracing::warn!(%cause, "a leftover of a stopped run stays for a later opening");
                }
                Err(error) => return Err(error),
            }
        }
    }
    Ok(removed)
}

/// Flushes the directory entries of `directory` to the disk where the operating system lets a program do so.
///
/// Unix flushes the directory itself. Windows offers no directory flush to a program that opens files through the
/// standard library; NTFS journals the rename, and the journal of the project replays any entry whose
/// materialization the system lost.
pub(super) fn sync_directory(directory: &Path) -> io::Result<()> {
    #[cfg(unix)]
    {
        fs::File::open(directory)?.sync_all()
    }
    #[cfg(not(unix))]
    {
        fs::metadata(directory).map(|_| ())
    }
}
