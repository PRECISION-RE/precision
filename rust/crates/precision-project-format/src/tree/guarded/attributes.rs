//! Access rights and extended attributes of a replacement on Unix.

use std::fs::File;
use std::io;
use std::os::unix::fs::{MetadataExt, chown};
use std::path::Path;

/// Copies metadata from the file opened for comparison, even if its name changes.
///
/// A failed copy leaves the original in place. A file with the wrong owner or permissions could
/// make a private project readable by other accounts.
pub(super) fn carry(from: &File, to: &Path) -> io::Result<()> {
    let source = from.metadata()?;
    let destination = std::fs::metadata(to)?;
    if (source.uid(), source.gid()) != (destination.uid(), destination.gid()) {
        chown(to, Some(source.uid()), Some(source.gid()))?;
    }
    // Changing the owner can clear the set-user-ID and set-group-ID bits.
    std::fs::set_permissions(to, source.permissions())?;
    carry_extended(from, to)
}

/// Access control lists on Linux are among the extended attributes.
#[cfg(any(target_os = "linux", target_os = "android", target_vendor = "apple"))]
fn carry_extended(from: &File, to: &Path) -> io::Result<()> {
    use rustix::fs::{XattrFlags, fgetxattr, flistxattr, setxattr};
    use rustix::io::Errno;

    let mut none = [0_u8; 0];
    let length = match flistxattr(from, &mut none[..]) {
        Ok(0) | Err(Errno::NOTSUP) => return Ok(()),
        Ok(length) => length,
        Err(error) => return Err(error.into()),
    };
    let mut names = vec![0_u8; length];
    let read = flistxattr(from, &mut names[..])?;
    let names = names.get(..read).ok_or(io::ErrorKind::InvalidData)?;
    for name in names
        .split(|byte| *byte == 0)
        .filter(|name| !name.is_empty())
    {
        let size = fgetxattr(from, name, &mut none[..])?;
        // A zero length asks for the size again. A nonempty buffer reads even an empty value,
        // and a value that grew too large is refused before publication.
        let mut value = vec![0_u8; size.max(1)];
        let read = fgetxattr(from, name, &mut value[..])?;
        let value = value.get(..read).ok_or(io::ErrorKind::InvalidData)?;
        setxattr(to, name, value, XattrFlags::empty())?;
    }
    Ok(())
}

/// No extended attribute interface is available on this platform.
#[cfg(not(any(target_os = "linux", target_os = "android", target_vendor = "apple")))]
fn carry_extended(_from: &File, _to: &Path) -> io::Result<()> {
    Ok(())
}
