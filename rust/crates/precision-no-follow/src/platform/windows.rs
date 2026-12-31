//! Each entry is opened itself, and the attributes of the handle say what it is.
//! A held folder shares no rename or removal, so no link can take its place while it is held.

use std::ffi::OsStr;
use std::fs::{File, Metadata, OpenOptions};
use std::io;
use std::os::windows::fs::{FileTypeExt, MetadataExt, OpenOptionsExt};
use std::path::Path;

use super::Refused;
use crate::constants::{
    ERROR_ACCESS_DENIED, ERROR_SHARING_VIOLATION, FILE_ATTRIBUTE_REPARSE_POINT,
    FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_READ_ATTRIBUTES,
    FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE,
};

/// The folder the user named, its own links followed.
pub(crate) fn open_root(path: &Path) -> io::Result<File> {
    let folder = OpenOptions::new()
        .access_mode(FILE_READ_ATTRIBUTES)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
        .open(path)?;
    if folder.metadata()?.is_dir() {
        Ok(folder)
    } else {
        Err(io::ErrorKind::NotADirectory.into())
    }
}

pub(crate) fn open_entry_folder(
    _folder: &File,
    path: &Path,
    name: &OsStr,
) -> Result<File, Refused> {
    let entry = path.join(name);
    let mut held = OpenOptions::new();
    held.read(true)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT);
    let folder = match held.open(&entry) {
        Ok(folder) => folder,
        // Another program holds the folder for a removal of its own: it is looked at, and not held.
        Err(error) if error.raw_os_error() == Some(ERROR_SHARING_VIOLATION) => held
            .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE)
            .open(&entry)?,
        // A folder this account may not list is looked at, and not held.
        Err(error) if error.raw_os_error() == Some(ERROR_ACCESS_DENIED) => OpenOptions::new()
            .access_mode(FILE_READ_ATTRIBUTES)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
            .open(&entry)?,
        Err(error) => return Err(error.into()),
    };
    let metadata = folder.metadata()?;
    refuse_link(&metadata)?;
    if !metadata.is_dir() {
        return Err(io::Error::from(io::ErrorKind::NotADirectory).into());
    }
    Ok(folder)
}

pub(crate) fn open_entry_file(_folder: &File, path: &Path, name: &OsStr) -> Result<File, Refused> {
    let entry = path.join(name);
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
        .open(&entry)?;
    let metadata = file.metadata()?;
    refuse_link(&metadata)?;
    if metadata.is_dir() {
        return Err(io::Error::from(io::ErrorKind::IsADirectory).into());
    }
    if metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0 {
        return Ok(file);
    }
    // A placeholder of a sync provider is not a link: it is read the ordinary way, which fills it.
    let filled = File::open(&entry)?;
    if same_file::Handle::from_file(file)? == same_file::Handle::from_file(filled.try_clone()?)? {
        Ok(filled)
    } else {
        Err(Refused::Link { folder: false })
    }
}

/// A link of any kind: the standard library calls every reparse point that stands for another path a link.
fn refuse_link(metadata: &Metadata) -> Result<(), Refused> {
    let kind = metadata.file_type();
    if kind.is_symlink() {
        Err(Refused::Link {
            folder: kind.is_symlink_dir(),
        })
    } else {
        Ok(())
    }
}
