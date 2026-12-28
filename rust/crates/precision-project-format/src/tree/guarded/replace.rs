//! Putting a file under a name while the file that held the name stays.

use std::io;
use std::path::Path;

use super::displaced::Displaced;
use super::rename::{move_without_replacing, publish_private};

/// The one step of a system that puts a file under a name and moves the other to a third name.
///
/// False when the file system or the kind of the target offers none.
pub(super) type Exchange = dyn Fn(&Path, &Path, &Path) -> io::Result<bool>;

/// Puts `source` under the name of `target`, and moves the file that held the name to `spare`.
///
/// Where the system has one step for both, the name is never without a file.
/// Otherwise an exclusive move from a known proposal leaves proof of an interrupted publication.
/// Restoring an existing backup uses its own stable name and needs no separate proposal.
/// `spare` must hold nothing.
///
/// # Errors
///
/// [`io::ErrorKind::AlreadyExists`] when `spare` is taken, or another program took the name meanwhile.
/// The errors of the file system otherwise.
pub(super) fn take_place(
    target: &Path,
    source: &Path,
    spare: &Path,
    proposal: Option<&Path>,
    exchange: &Exchange,
) -> io::Result<Displaced> {
    // The one step of Windows would overwrite what an earlier attempt left there.
    match spare.symlink_metadata() {
        Ok(_) => return Err(io::ErrorKind::AlreadyExists.into()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }
    if exchange(target, source, spare)? {
        return Ok(Displaced::direct(spare));
    }
    // Only an exclusive rename consumes the proposal at the very moment the working name
    // becomes occupied. A link followed by an unlink cannot provide that evidence.
    let pending = if let Some(path) = proposal {
        match move_without_replacing(source, path) {
            Ok(()) => Some(path),
            Err(error) if error.kind() == io::ErrorKind::Unsupported => None,
            Err(error) => return Err(error),
        }
    } else {
        None
    };
    let displaced = Displaced::take(target, spare)?;
    let published = match pending {
        Some(path) => move_without_replacing(path, target),
        None => publish_private(source, target),
    };
    published.inspect_err(|_| {
        if let Err(error) = publish_private(displaced.path(), target) {
            tracing::warn!(spare = %spare.display(), %error, "a file stays set aside");
        }
    })?;
    Ok(displaced)
}

/// The one step of Windows; false when the file system or the kind of the target offers none.
#[cfg(windows)]
pub(super) fn exchange(target: &Path, source: &Path, spare: &Path) -> io::Result<bool> {
    use winsafe::{ReplaceFile, co};

    let (Some(replaced), Some(replacement), Some(backup)) =
        (target.to_str(), source.to_str(), spare.to_str())
    else {
        return Ok(false);
    };
    match ReplaceFile(
        replaced,
        replacement,
        Some(backup),
        co::REPLACEFILE::default(),
    ) {
        Ok(()) => Ok(true),
        Err(
            co::ERROR::SYMLINK_NOT_SUPPORTED
            | co::ERROR::NOT_SUPPORTED
            | co::ERROR::INVALID_FUNCTION
            | co::ERROR::INVALID_PARAMETER,
        ) => Ok(false),
        Err(code) => {
            // The replaced file moved aside and the new one did not take its name: it goes back.
            if code == co::ERROR::UNABLE_TO_MOVE_REPLACEMENT_2 {
                publish_private(spare, target)?;
            }
            Err(io::Error::from_raw_os_error(u32::from(code).cast_signed()))
        }
    }
}

/// The exchange of two names; false when the file system offers none.
#[cfg(any(target_os = "linux", target_os = "android", target_vendor = "apple"))]
pub(super) fn exchange(target: &Path, source: &Path, spare: &Path) -> io::Result<bool> {
    use rustix::fs::{CWD, RenameFlags, renameat_with};
    use rustix::io::Errno;

    // The file that held the name ends under the name it is exchanged with, which must be `spare`.
    publish_private(source, spare)?;
    match renameat_with(CWD, spare, CWD, target, RenameFlags::EXCHANGE) {
        Ok(()) => Ok(true),
        Err(error) => {
            publish_private(spare, source)?;
            match error {
                Errno::INVAL | Errno::NOSYS | Errno::NOTSUP => Ok(false),
                // The name lost its file meanwhile: the caller looks again.
                Errno::NOENT => Err(io::ErrorKind::AlreadyExists.into()),
                error => Err(error.into()),
            }
        }
    }
}

/// No system step keeps the file it replaces here.
#[cfg(not(any(
    windows,
    target_os = "linux",
    target_os = "android",
    target_vendor = "apple"
)))]
pub(super) fn exchange(_target: &Path, _source: &Path, _spare: &Path) -> io::Result<bool> {
    Ok(false)
}
