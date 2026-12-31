use std::io;
use std::path::Path;

/// Whether `first` and `second` are one entry of the file system, however they are spelled.
/// A link is its own entry, not the one it leads to.
///
/// # Errors
///
/// The answer of the system when an entry that exists cannot be looked at.
pub fn same_entry(first: &Path, second: &Path) -> io::Result<bool> {
    Ok(match (entry(first)?, entry(second)?) {
        (Some(first), Some(second)) => first == second,
        _ => false,
    })
}

/// Whether both paths lead to one folder, links followed.
///
/// # Errors
///
/// The errors of [`same_entry`].
pub fn same_folder(first: &Path, second: &Path) -> io::Result<bool> {
    Ok(match (folder(first)?, folder(second)?) {
        (Some(first), Some(second)) => first == second,
        _ => false,
    })
}

/// No entry for an answer that says the name leads nowhere, or that no entry could have it.
/// A name the system says it cannot hold was not written there by anything.
fn absent<Found>(error: io::Error) -> io::Result<Option<Found>> {
    match error.kind() {
        io::ErrorKind::NotFound | io::ErrorKind::NotADirectory | io::ErrorKind::InvalidFilename => {
            Ok(None)
        }
        _ if refused_bytes(&error) => Ok(None),
        _ => Err(error),
    }
}

/// Whether the file system refused the bytes of a name, which the file systems of macOS do for what is no UTF-8.
#[cfg(target_vendor = "apple")]
fn refused_bytes(error: &io::Error) -> bool {
    error.raw_os_error() == Some(rustix::io::Errno::ILSEQ.raw_os_error())
}

#[cfg(not(target_vendor = "apple"))]
const fn refused_bytes(_error: &io::Error) -> bool {
    false
}

#[cfg(unix)]
type Identity = (u64, u64);

#[cfg(unix)]
fn identity_of(metadata: &std::fs::Metadata) -> Identity {
    use std::os::unix::fs::MetadataExt;

    (metadata.dev(), metadata.ino())
}

#[cfg(unix)]
fn entry(path: &Path) -> io::Result<Option<Identity>> {
    match std::fs::symlink_metadata(path) {
        Ok(metadata) => Ok(Some(identity_of(&metadata))),
        Err(error) => absent(error),
    }
}

#[cfg(unix)]
fn folder(path: &Path) -> io::Result<Option<Identity>> {
    match std::fs::metadata(path) {
        Ok(metadata) => Ok(metadata.is_dir().then(|| identity_of(&metadata))),
        Err(error) => absent(error),
    }
}

#[cfg(windows)]
type Identity = same_file::Handle;

#[cfg(windows)]
fn identified(path: &Path, flags: u32) -> io::Result<Option<Identity>> {
    use std::os::windows::fs::OpenOptionsExt;

    use crate::constants::FILE_READ_ATTRIBUTES;

    let opened = std::fs::OpenOptions::new()
        .access_mode(FILE_READ_ATTRIBUTES)
        .custom_flags(flags)
        .open(path);
    match opened {
        Ok(file) => same_file::Handle::from_file(file).map(Some),
        Err(error) => absent(error),
    }
}

#[cfg(windows)]
fn entry(path: &Path) -> io::Result<Option<Identity>> {
    use crate::constants::{FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT};

    identified(
        path,
        FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT,
    )
}

#[cfg(windows)]
fn folder(path: &Path) -> io::Result<Option<Identity>> {
    use crate::constants::FILE_FLAG_BACKUP_SEMANTICS;

    match std::fs::metadata(path) {
        Ok(metadata) if metadata.is_dir() => identified(path, FILE_FLAG_BACKUP_SEMANTICS),
        Ok(_) => Ok(None),
        Err(error) => absent(error),
    }
}
