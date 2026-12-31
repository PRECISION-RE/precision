use std::fs::{self, File};
use std::io;
use std::path::Path;

use crate::error::{LinkRefused, LookError};
use crate::folder::Folder;
use crate::held::{hold, leads_to_folder};
use crate::reader::Reader;

/// Refuses a link on the way to `relative` below `root`, or at `relative` itself.
///
/// # Errors
///
/// The errors of [`hold`].
pub fn look(root: &Path, relative: impl AsRef<Path>) -> Result<(), LookError> {
    hold(root, relative).map(drop)
}

/// [`look`], then the same for every file and folder below `relative`.
///
/// The first link in the order of the names is the one refused.
///
/// # Errors
///
/// The errors of [`hold`], and those of listing a folder.
pub fn look_below(root: &Path, relative: impl AsRef<Path>) -> Result<(), LookError> {
    let top = hold(root, relative)?;
    match fs::symlink_metadata(&*top) {
        Ok(metadata) if metadata.is_dir() => look_into(root, &top),
        Ok(_) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(LookError::io(top.to_path_buf())(error)),
    }
}

/// The listing says what each entry is, so a tree costs one listing for each of its folders.
fn look_into(root: &Path, folder: &Path) -> Result<(), LookError> {
    let listing = match fs::read_dir(folder) {
        Ok(listing) => listing,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(LookError::io(folder.to_path_buf())(error)),
    };
    let mut entries = listing
        .map(|entry| {
            let entry = entry?;
            Ok((entry.file_name(), entry.file_type()?))
        })
        .collect::<io::Result<Vec<_>>>()
        .map_err(LookError::io(folder.to_path_buf()))?;
    entries.sort_by(|left, right| left.0.cmp(&right.0));
    for (name, kind) in entries {
        let path = folder.join(name);
        if kind.is_symlink() {
            let leads = fs::symlink_metadata(&path).is_ok_and(|found| leads_to_folder(&found));
            return Err(LookError::Linked(LinkRefused::new(root, path, leads)));
        }
        if kind.is_dir() {
            look_into(root, &path)?;
        }
    }
    Ok(())
}

/// The file at `relative` below `root` opened for reading without following a link, `None` when there is none.
///
/// # Errors
///
/// The errors of [`Reader::open`].
pub fn open(root: &Path, relative: impl AsRef<Path>) -> Result<Option<File>, LookError> {
    Reader::new(root).open(relative)
}

/// Opens the file at `path` for reading, unless `path` itself is a link.
///
/// The folders above it are those of the caller, who holds them when they may have come from somebody else.
///
/// # Errors
///
/// The errors of opening a file, and a [`LinkRefused`] inside the error for a link.
pub fn open_file(path: &Path) -> io::Result<File> {
    let (Some(folder), Some(name)) = (path.parent(), path.file_name()) else {
        return Err(io::ErrorKind::InvalidInput.into());
    };
    let folder = if folder.as_os_str().is_empty() {
        Path::new(".")
    } else {
        folder
    };
    match Folder::root(folder) {
        Ok(folder) => Ok(folder
            .file(name)?
            .ok_or_else(|| io::Error::from(io::ErrorKind::NotFound))?),
        // Nothing is below what is not a folder, and the system says so in its own words.
        Err(error) if error.kind() == io::ErrorKind::NotADirectory => File::open(path),
        Err(error) => Err(error),
    }
}
