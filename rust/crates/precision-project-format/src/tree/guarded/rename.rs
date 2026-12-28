//! Moves to a free name. A check followed by an ordinary rename can overwrite a concurrent save.

use std::io;
use std::path::Path;

/// Moves `from` to `to` only if no file occupies that name.
///
/// # Errors
///
/// An occupied name gives [`io::ErrorKind::AlreadyExists`].
/// A working name cannot be moved in two operations. Between linking and unlinking it, a
/// concurrent save could put a different file under the name that would then be removed.
pub(super) fn move_without_replacing(from: &Path, to: &Path) -> io::Result<()> {
    #[cfg(windows)]
    if let (Some(from), Some(to)) = (from.to_str(), to.to_str()) {
        use winsafe::{MoveFileEx, co};

        return MoveFileEx(from, Some(to), co::MOVEFILE::default())
            .map_err(|code| io::Error::from_raw_os_error(u32::from(code).cast_signed()));
    }

    #[cfg(any(target_os = "linux", target_os = "android", target_vendor = "apple"))]
    {
        use rustix::fs::{CWD, RenameFlags, renameat_with};
        use rustix::io::Errno;

        match renameat_with(CWD, from, CWD, to, RenameFlags::NOREPLACE) {
            Ok(()) => return Ok(()),
            Err(Errno::INVAL | Errno::NOSYS | Errno::NOTSUP) => {}
            Err(error) => return Err(error.into()),
        }
    }

    Err(io::ErrorKind::Unsupported.into())
}

/// Staged files and displaced backups have private source names. Claim the destination exclusively.
pub(super) fn publish_private(from: &Path, to: &Path) -> io::Result<()> {
    match move_without_replacing(from, to) {
        Err(error) if error.kind() == io::ErrorKind::Unsupported => link_then_remove(from, to),
        result => result,
    }
}

/// Creating a hard link reserves the new name before the private one is removed.
fn link_then_remove(from: &Path, to: &Path) -> io::Result<()> {
    std::fs::hard_link(from, to)?;
    std::fs::remove_file(from)
}

#[cfg(test)]
mod tests {
    use std::{fs, io};

    use super::link_then_remove;

    #[test]
    fn fallback_never_overwrites_a_name_claimed_by_another_writer() {
        let directory = tempfile::tempdir().unwrap();
        let staged = directory.path().join("staged");
        let target = directory.path().join("entity");
        fs::write(&staged, b"recorded").unwrap();
        fs::write(&target, b"outside").unwrap();

        let error = link_then_remove(&staged, &target).unwrap_err();

        assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(fs::read(&target).unwrap(), b"outside");
        assert_eq!(fs::read(&staged).unwrap(), b"recorded");
    }
}
