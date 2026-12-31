//! Reads and changes of a file that another program may hold open for a moment.

use std::cell::Cell;
use std::io;
use std::path::{Path, PathBuf};

use super::held_file_wait::HeldFileWait;

/// Runs `attempt`, which reads or changes the file at `path`, and waits out a program that holds it open.
///
/// `staged` receives the temporary sibling that a replacement moves onto `path`.
/// `writes` tells an attempt that replaces the content, which a read-only attribute forbids.
/// Windows refuses a file that a handle holds without sharing what the attempt asks.
/// The attempt is made again with growing waits, for as long as `wait` has time left.
/// A refusal that no wait can lift is returned at once.
///
/// # Errors
///
/// The error of `attempt`, carrying a [`FileChangeRefusal`](super::FileChangeRefusal) when the system denied it.
#[cfg(windows)]
pub(super) fn wait_out_holders<T>(
    path: &Path,
    staged: &Cell<Option<PathBuf>>,
    writes: bool,
    wait: &mut HeldFileWait,
    attempt: impl FnMut() -> io::Result<T>,
) -> io::Result<T> {
    use std::time::Instant;

    use backon::{BlockingRetryable, ExponentialBuilder};

    use crate::constants::{HELD_FILE_FIRST_WAIT, HELD_FILE_LONGEST_WAIT};

    let schedule = ExponentialBuilder::default()
        .with_min_delay(HELD_FILE_FIRST_WAIT)
        .with_max_delay(HELD_FILE_LONGEST_WAIT)
        .without_max_times();
    let remaining = wait.remaining();
    let mut refused_since = None;
    let outcome = attempt
        .retry(schedule)
        .when(|error| {
            may_pass(path, writes, error)
                && refused_since.get_or_insert_with(Instant::now).elapsed() < remaining
        })
        .notify(|error, delay| {
            tracing::debug!(path = %path.display(), ?delay, %error, "a file is refused, trying again");
        })
        .call();
    let waited = refused_since.map(|since| since.elapsed());
    if let Some(waited) = waited {
        wait.spend(waited);
    }
    match outcome {
        Ok(value) => {
            if let Some(waited) = waited {
                tracing::warn!(path = %path.display(), ?waited, "a refused file passed after a wait");
            }
            Ok(value)
        }
        Err(error) if is_denial(path, &error) => {
            Err(refusal(path, staged.take().as_deref(), writes, error))
        }
        Err(error) => Err(error),
    }
}

/// Runs `attempt`: an open handle does not refuse the read or the change of a file on this system.
///
/// An attempt that found the name changed under it, which it reports as already existing, is made again.
///
/// # Errors
///
/// The error of `attempt`.
#[cfg(not(windows))]
pub(super) fn wait_out_holders<T>(
    _path: &Path,
    _staged: &Cell<Option<PathBuf>>,
    _writes: bool,
    _wait: &mut HeldFileWait,
    mut attempt: impl FnMut() -> io::Result<T>,
) -> io::Result<T> {
    let mut left = crate::constants::LOOK_AGAIN_ATTEMPTS;
    loop {
        match attempt() {
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists && left > 0 => left -= 1,
            outcome => return outcome,
        }
    }
}

/// Whether `error` is a refusal that a holder of the file at `path` can cause; a directory in the way is none.
#[cfg(windows)]
pub(super) fn is_denial(path: &Path, error: &io::Error) -> bool {
    use crate::constants::{
        ERROR_ACCESS_DENIED, ERROR_LOCK_VIOLATION, ERROR_SHARING_VIOLATION,
        ERROR_UNABLE_TO_MOVE_REPLACEMENT, ERROR_UNABLE_TO_MOVE_REPLACEMENT_2,
        ERROR_UNABLE_TO_REMOVE_REPLACED,
    };

    matches!(
        error.raw_os_error(),
        Some(
            ERROR_ACCESS_DENIED
                | ERROR_SHARING_VIOLATION
                | ERROR_LOCK_VIOLATION
                | ERROR_UNABLE_TO_REMOVE_REPLACED
                | ERROR_UNABLE_TO_MOVE_REPLACEMENT
                | ERROR_UNABLE_TO_MOVE_REPLACEMENT_2
        )
    ) && !path.is_dir()
}

/// No refusal comes from a holder of the file on this system.
#[cfg(not(windows))]
pub(super) fn is_denial(_path: &Path, _error: &io::Error) -> bool {
    false
}

/// Whether a later attempt can succeed where `error` refused this one.
///
/// A file that appeared between a look at its name and its publication is looked at again.
#[cfg(windows)]
fn may_pass(path: &Path, writes: bool, error: &io::Error) -> bool {
    error.kind() == io::ErrorKind::AlreadyExists
        || (is_denial(path, error)
            && !(writes && is_read_only(path))
            && !is_forbidden_by_rights(path))
}

/// The refusal `error` with its cause as the file system states it now.
///
/// A refusal that neither the attribute nor the rights explain comes from a holder, also one that has just left.
#[cfg(windows)]
pub(super) fn refusal(
    path: &Path,
    staged: Option<&Path>,
    writes: bool,
    error: io::Error,
) -> io::Error {
    use super::FileChangeRefusal;
    use crate::constants::{ERROR_LOCK_VIOLATION, ERROR_SHARING_VIOLATION};

    let kind = error.kind();
    let held = [Some(path), staged]
        .into_iter()
        .flatten()
        .find(|file| is_held(file));
    let not_shared = matches!(
        error.raw_os_error(),
        Some(ERROR_SHARING_VIOLATION | ERROR_LOCK_VIOLATION)
    );
    let unheld = held.is_none() && !not_shared;
    let shown = held.unwrap_or(path).to_path_buf();
    let cause = if unheld && writes && is_read_only(path) {
        FileChangeRefusal::ReadOnly {
            path: shown,
            source: error,
        }
    } else if unheld && is_forbidden_by_rights(path) {
        FileChangeRefusal::Denied {
            path: shown,
            source: error,
        }
    } else {
        FileChangeRefusal::HeldOpen {
            path: shown,
            source: error,
        }
    };
    io::Error::new(kind, cause)
}

/// The refusal `error`: no holder of a file refuses anything on this system.
#[cfg(not(windows))]
pub(super) fn refusal(
    _path: &Path,
    _staged: Option<&Path>,
    _writes: bool,
    error: io::Error,
) -> io::Error {
    error
}

/// Whether the file at `path` carries the read-only attribute.
#[cfg(windows)]
fn is_read_only(path: &Path) -> bool {
    std::fs::metadata(path).is_ok_and(|metadata| metadata.permissions().readonly())
}

/// Whether the rights of the account refuse to read or to delete a file that exists.
///
/// The system reports a holder as a sharing violation and a missing right as a denied access.
#[cfg(windows)]
fn is_forbidden_by_rights(path: &Path) -> bool {
    use crate::constants::ERROR_ACCESS_DENIED;

    let denied = |opened: io::Result<std::fs::File>| {
        opened.is_err_and(|error| error.raw_os_error() == Some(ERROR_ACCESS_DENIED))
    };
    std::fs::metadata(path).is_ok()
        && (denied(std::fs::File::open(path)) || denied(open_for_deletion(path)))
}

/// Whether a handle on `path` refuses its deletion: the system then refuses to open it for deletion.
#[cfg(windows)]
pub(super) fn is_held(path: &Path) -> bool {
    use crate::constants::ERROR_SHARING_VIOLATION;

    open_for_deletion(path)
        .is_err_and(|error| error.raw_os_error() == Some(ERROR_SHARING_VIOLATION))
}

/// Opens `path` with the right to delete it, which changes nothing.
#[cfg(windows)]
pub(super) fn open_for_deletion(path: &Path) -> io::Result<std::fs::File> {
    use std::os::windows::fs::OpenOptionsExt;

    use crate::constants::{
        DELETE_ACCESS, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT,
    };

    std::fs::OpenOptions::new()
        .access_mode(DELETE_ACCESS)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)
}

#[cfg(test)]
#[cfg(windows)]
mod tests {
    use std::fs;
    use std::io;

    use super::refusal;
    use crate::constants::ERROR_ACCESS_DENIED;
    use crate::tree::error::FileChangeRefusal;

    #[test]
    fn a_holder_that_left_after_the_last_attempt_is_named_a_holder_and_not_a_missing_right() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("left");
        fs::write(&path, b"content").unwrap();

        let error = refusal(
            &path,
            None,
            true,
            io::Error::from_raw_os_error(ERROR_ACCESS_DENIED),
        );

        assert!(
            matches!(
                FileChangeRefusal::carried_by(&error),
                Some(FileChangeRefusal::HeldOpen { .. })
            ),
            "{error:?}"
        );
    }
}
