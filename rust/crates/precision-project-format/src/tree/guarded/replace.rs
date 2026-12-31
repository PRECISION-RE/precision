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
/// Where the system exchanges two names in one step, the name is never without a file.
/// Otherwise two exclusive moves vacate the name and then give it to the new file.
/// Neither move replaces anything, so what another program puts under the name between the two stays there.
/// `vacated` runs between them.
///
/// The new file first takes the name `proposal`, which only its publication consumes.
/// Its presence tells a replacement stopped between the two moves from a removal made after the second one.
/// A restoration gives no proposal: the version that goes back is itself consumed by its publication.
/// `spare` must hold nothing.
///
/// # Errors
///
/// [`io::ErrorKind::AlreadyExists`] when `spare` is taken, or another program took the name meanwhile.
/// The errors of the file system otherwise.
/// A failure that leaves the name to its file leaves no proposal.
pub(super) fn take_place(
    target: &Path,
    source: &Path,
    spare: &Path,
    proposal: Option<&Path>,
    exchange: &Exchange,
    vacated: &dyn Fn(),
) -> io::Result<Displaced> {
    // An exchange would overwrite what an earlier attempt left there.
    match spare.symlink_metadata() {
        Ok(_) => return Err(io::ErrorKind::AlreadyExists.into()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }
    let proposed = match proposal {
        Some(path) => match move_without_replacing(source, path) {
            Ok(()) => Some(path),
            Err(error) if error.kind() == io::ErrorKind::Unsupported => None,
            Err(error) => return Err(error),
        },
        None => None,
    };
    let publish = || {
        if exchange(target, proposed.unwrap_or(source), spare)? {
            return Ok(Displaced::direct(spare));
        }
        let displaced = Displaced::take(target, spare)?;
        vacated();
        let published = match proposed {
            Some(path) => move_without_replacing(path, target),
            None => publish_private(source, target),
        };
        published.inspect_err(|_| {
            if let Err(error) = publish_private(displaced.path(), target) {
                tracing::warn!(spare = %spare.display(), %error, "a file stays set aside");
            }
        })?;
        Ok(displaced)
    };
    publish().inspect_err(|_| {
        if let Some(path) = proposed {
            withdraw(target, spare, path);
        }
    })
}

/// Removes the proposal of a publication that did not happen, while the name still has its file.
///
/// A name left vacant keeps it: the next settlement needs it to give the name its file back.
fn withdraw(target: &Path, spare: &Path, proposal: &Path) {
    if target.symlink_metadata().is_ok()
        && spare.symlink_metadata().is_err()
        && let Err(error) = std::fs::remove_file(proposal)
        && error.kind() != io::ErrorKind::NotFound
    {
        tracing::debug!(proposal = %proposal.display(), %error, "a proposal is left for the settlement");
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

/// No system step keeps the file it replaces here without vacating its name between two renames.
///
/// The replacement of Windows is such a pair, and its second rename takes the place of whatever holds the name.
#[cfg(not(any(target_os = "linux", target_os = "android", target_vendor = "apple")))]
#[expect(
    clippy::unnecessary_wraps,
    reason = "the step of every system has one signature, and another one can fail"
)]
pub(super) fn exchange(_target: &Path, _source: &Path, _spare: &Path) -> io::Result<bool> {
    Ok(false)
}
