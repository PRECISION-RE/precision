//! Publishes a staged file while keeping the version displaced by the operation.
//!
//! A preliminary read avoids staging unchanged files. The last read before publication checks
//! the open file, but another program can still replace its name. The displaced file is therefore
//! checked again before it can be discarded. A Windows handle excludes writers to the open file.
//! On Unix an existing descriptor can still write after the last comparison.

use std::cell::Cell;
use std::fs::{File, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};

use precision_resource_bounds::ResourceBounds;
use tempfile::TempPath;

#[cfg(unix)]
use super::attributes::carry;
use super::displaced::Displaced;
use super::file_change::FileChange;
use super::judge::Judge;
use super::rename::publish_private;
use super::replace::{Exchange, exchange, take_place};
use super::set_aside::{
    aside_of, exchanged_of, judge_aside, proposal_of, retain_reviewed, settle, unsettled,
};
use crate::tree::bounded_read::{read_bounded, read_opened};
use crate::tree::durable_file::{
    directory_of, existing_target, native_target, stage, sync_directory,
};
use crate::tree::error::{FileChangeError, ReadError};
use crate::tree::held_file::{is_denial, wait_out_holders};
use crate::tree::held_file_wait::HeldFileWait;

/// Writes `replacement` at `path`, or removes the file, only over content that `admits` accepts to lose.
///
/// `replacement` is `None` for a removal, and `admits` receives `None` for a file that does not exist.
/// A file that already holds what the change writes is left alone without asking `admits`.
/// A file is created only where none is.
/// Programs that hold the file are waited for within `wait`.
///
/// # Errors
///
/// [`FileChangeError::Read`] when what a file holds cannot be read within `bounds`.
/// [`FileChangeError::Change`] when a file cannot be changed.
/// A file that was set aside and could not be judged stays for the next change of `path`.
pub fn change_file_over(
    path: &Path,
    replacement: Option<&[u8]>,
    bounds: &ResourceBounds,
    wait: &mut HeldFileWait,
    admits: impl Fn(Option<&[u8]>) -> bool,
) -> Result<FileChange, FileChangeError> {
    change_with(
        path,
        replacement,
        bounds,
        wait,
        Prior::Admit(&admits),
        Steps::of_the_system(),
    )
}

/// Judges what an earlier change of `path` set aside and did not judge, before the file is looked at.
///
/// `admits` and `wrote` are the questions of the change that set it aside.
/// Returns where a version of another program stays beside the name, when the name holds yet another.
///
/// # Errors
///
/// The errors of [`change_file_over`].
pub fn settle_set_aside(
    path: &Path,
    bounds: &ResourceBounds,
    wait: &mut HeldFileWait,
    admits: impl Fn(Option<&[u8]>) -> bool,
    wrote: impl Fn(Option<&[u8]>) -> bool,
) -> Result<Option<PathBuf>, FileChangeError> {
    let target = existing_target(path).map_err(FileChangeError::Change)?;
    let judge = Judge {
        admits: &admits,
        wrote: &wrote,
    };
    let kept = settle(&target, judge, bounds, wait)?;
    Ok(kept.map(|kept| as_named(path, &kept)))
}

/// Reads the version that would occupy the working name after settling a stopped change.
///
/// No file is moved, removed or created. This lets a read-only reviewer see a saved edit even
/// when the working name already holds the post-image. Unrelated backups stay beside that name.
///
/// # Errors
///
/// The errors of inspecting and reading the working file and any displaced copy.
pub fn read_recovered_file(
    path: &Path,
    bounds: &ResourceBounds,
    wait: &mut HeldFileWait,
    admits: impl Fn(Option<&[u8]>) -> bool,
    wrote: impl Fn(Option<&[u8]>) -> bool,
) -> Result<Option<Vec<u8>>, FileChangeError> {
    let target = existing_target(path).map_err(FileChangeError::Change)?;
    super::set_aside::preview(
        &target,
        Judge {
            admits: &admits,
            wrote: &wrote,
        },
        bounds,
        wait,
    )
}

/// Publishes a human choice over exactly the version that was reviewed.
///
/// Uses the same guarded publication as ordinary replay. The displaced file, including its
/// metadata, goes to a free sibling name only after the actual version has been checked.
///
/// # Errors
///
/// The errors of [`change_file_over`].
pub fn change_file_preserving(
    path: &Path,
    replacement: Option<&[u8]>,
    reviewed: Option<&[u8]>,
    bounds: &ResourceBounds,
    wait: &mut HeldFileWait,
) -> Result<FileChange, FileChangeError> {
    change_with(
        path,
        replacement,
        bounds,
        wait,
        Prior::Retain(reviewed),
        Steps::of_the_system(),
    )
}

/// Reads the file at `path` as [`read_bounded`] does, and waits within `wait` for a program that refuses the read.
///
/// # Errors
///
/// The errors of [`read_bounded`].
pub fn read_held_file(
    path: &Path,
    bounds: &ResourceBounds,
    wait: &mut HeldFileWait,
) -> Result<Vec<u8>, ReadError> {
    wait_out_holders(path, &Cell::default(), false, wait, || {
        match read_bounded(path, bounds) {
            Err(ReadError::Io(error)) if is_denial(path, &error) => Err(error),
            read => Ok(read),
        }
    })?
}

/// The path of `kept`, a sibling of the file at `path`, in the directory as the caller named it.
fn as_named(path: &Path, kept: &Path) -> PathBuf {
    kept.file_name()
        .map_or_else(|| kept.to_path_buf(), |name| path.with_file_name(name))
}

/// What the file at `path` holds, `None` when there is none.
pub(super) fn read_present(
    path: &Path,
    bounds: &ResourceBounds,
    wait: &mut HeldFileWait,
) -> Result<Option<Vec<u8>>, FileChangeError> {
    match read_held_file(path, bounds, wait) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(ReadError::Io(error)) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error.into()),
    }
}

/// The two steps of a change that a test takes the place of.
#[derive(Clone, Copy)]
struct Steps<'steps> {
    /// Runs after the look that decides and before the name changes.
    between: &'steps dyn Fn(),
    /// The step of the system that puts a file under a name and sets the other aside.
    exchange: &'steps Exchange,
}

impl Steps<'_> {
    fn of_the_system() -> Self {
        Self {
            between: &|| {},
            exchange: &exchange,
        }
    }
}

/// What one attempt of a change came to.
enum Step {
    /// Nothing is left to do.
    Settled(FileChange),
    /// The file that held the name is set aside and not judged; the handle keeps writers away until it is.
    Moved(File, Displaced),
    /// A failed move left a backup. Settle it before another attempt can accept the working name.
    Interrupted(io::Error),
}

/// What may be displaced, and whether it must remain available afterwards.
#[derive(Clone, Copy)]
enum Prior<'a> {
    Admit(&'a dyn Fn(Option<&[u8]>) -> bool),
    Retain(Option<&'a [u8]>),
}

/// The change of [`change_file_over`].
fn change_with(
    path: &Path,
    replacement: Option<&[u8]>,
    bounds: &ResourceBounds,
    wait: &mut HeldFileWait,
    prior: Prior<'_>,
    steps: Steps<'_>,
) -> Result<FileChange, FileChangeError> {
    let target = match replacement {
        Some(_) => native_target(path),
        None => existing_target(path),
    }
    .map_err(FileChangeError::Change)?;
    let wrote = |content: Option<&[u8]>| content == replacement;
    let admits = |content: Option<&[u8]>| match prior {
        Prior::Admit(accepts) => accepts(content),
        Prior::Retain(expected) => content == expected,
    };
    let judge = Judge {
        admits: &admits,
        wrote: &wrote,
    };
    // A previous backup was never part of a decision about the working name.
    let settlement = match prior {
        Prior::Admit(_) => judge,
        Prior::Retain(_) => Judge {
            admits: &|_| false,
            ..judge
        },
    };
    if let Some(kept) = settle(&target, settlement, bounds, wait)? {
        return Ok(FileChange::SetAside {
            kept: as_named(path, &kept),
        });
    }
    // A file that needs nothing, or that cannot be changed, stages nothing.
    let seen = read_present(&target, bounds, wait)?;
    if wrote(seen.as_deref()) {
        return Ok(FileChange::Unneeded);
    }
    if !admits(seen.as_deref()) {
        return Ok(FileChange::Refused(seen));
    }
    let step = publish(&target, replacement, bounds, wait, judge, steps)?;
    let change = match step {
        Step::Settled(change) => change,
        Step::Interrupted(error) => {
            if let Some(kept) = settle(&target, settlement, bounds, wait)? {
                FileChange::SetAside { kept }
            } else {
                let found = read_present(&target, bounds, wait)?;
                if wrote(found.as_deref()) {
                    FileChange::Unneeded
                } else if admits(found.as_deref()) {
                    return Err(FileChangeError::Change(error));
                } else {
                    FileChange::Refused(found)
                }
            }
        }
        Step::Moved(guard, aside) => {
            let result = match prior {
                Prior::Retain(_) => retain_reviewed(&target, aside.path(), judge, bounds, wait),
                Prior::Admit(_) => judge_aside(&target, aside.path(), judge, bounds, wait),
            };
            drop(guard);
            result?
        }
    };
    if change != FileChange::Unneeded {
        sync_directory(directory_of(&target))?;
    }
    Ok(match change {
        FileChange::Preserved { kept } => FileChange::Preserved {
            kept: as_named(path, &kept),
        },
        FileChange::SetAside { kept } => FileChange::SetAside {
            kept: as_named(path, &kept),
        },
        other => other,
    })
}

/// Each attempt stages and flushes before the decisive read. A failed Windows replacement
/// may already have copied attributes and named streams into the sibling, even on failure 1177.
fn publish(
    target: &Path,
    replacement: Option<&[u8]>,
    bounds: &ResourceBounds,
    wait: &mut HeldFileWait,
    judge: Judge<'_>,
    steps: Steps<'_>,
) -> Result<Step, FileChangeError> {
    let staged_path = Cell::default();
    wait_out_holders(target, &staged_path, replacement.is_some(), wait, || {
        let mut staged = replacement.map(|bytes| stage(target, bytes)).transpose()?;
        staged_path.set(staged.as_ref().map(|file| file.to_path_buf()));
        match attempt(target, bounds, judge, staged.as_mut(), steps) {
            Err(error) if unsettled(target)? => Ok(Ok(Step::Interrupted(error))),
            outcome => outcome,
        }
    })?
}

/// Reopens the target on each attempt and compares its bytes just before publication.
fn attempt(
    target: &Path,
    bounds: &ResourceBounds,
    judge: Judge<'_>,
    staged: Option<&mut TempPath>,
    steps: Steps<'_>,
) -> io::Result<Result<Step, FileChangeError>> {
    let guard = match open_guard(target) {
        Ok(guard) => Some(guard),
        Err(error) if error.kind() == io::ErrorKind::NotFound => None,
        Err(error) if is_denial(target, &error) => return Err(error),
        Err(error) => return Ok(Err(ReadError::Io(error).into())),
    };
    #[cfg(unix)]
    if let (Some(file), Some(sibling)) = (&guard, staged.as_deref()) {
        carry(file, sibling)?;
    }
    let found = match guard.as_ref().map(|file| read_opened(file, bounds)) {
        None => None,
        Some(Ok(bytes)) => Some(bytes),
        Some(Err(ReadError::Io(error))) if is_denial(target, &error) => return Err(error),
        Some(Err(error)) => return Ok(Err(error.into())),
    };
    if (judge.wrote)(found.as_deref()) {
        return Ok(Ok(Step::Settled(FileChange::Unneeded)));
    }
    if !(judge.admits)(found.as_deref()) {
        return Ok(Ok(Step::Settled(FileChange::Refused(found))));
    }
    (steps.between)();
    let step = match (guard, staged) {
        (None, Some(staged)) => {
            publish_private(staged, target).map_err(look_again)?;
            staged.disable_cleanup(true);
            Step::Settled(FileChange::Made)
        }
        // A removal of a file that does not exist writes what the name already holds.
        (None, None) => Step::Settled(FileChange::Unneeded),
        (Some(guard), Some(staged)) => {
            let aside = take_place(
                target,
                staged,
                &exchanged_of(target),
                Some(&proposal_of(target)),
                steps.exchange,
            )
            .map_err(look_again)?;
            staged.disable_cleanup(true);
            Step::Moved(guard, aside)
        }
        (Some(guard), None) => {
            let aside = Displaced::take(target, &aside_of(target)).map_err(look_again)?;
            Step::Moved(guard, aside)
        }
    };
    Ok(Ok(step))
}

/// A file that left its name between the look and the change is looked at again, like one that appeared.
fn look_again(error: io::Error) -> io::Error {
    if error.kind() == io::ErrorKind::NotFound {
        io::Error::new(io::ErrorKind::AlreadyExists, error)
    } else {
        error
    }
}

/// Opens the file for comparison, excluding writes through Windows handles.
pub(super) fn open_guard(path: &Path) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(windows)]
    {
        use crate::constants::{FILE_SHARE_DELETE, FILE_SHARE_READ};

        std::os::windows::fs::OpenOptionsExt::share_mode(
            &mut options,
            FILE_SHARE_READ | FILE_SHARE_DELETE,
        );
    }
    options.open(path)
}

#[cfg(test)]
mod tests;
