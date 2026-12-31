//! Publishes a staged file while keeping the version displaced by the operation.
//!
//! A preliminary read avoids staging unchanged files. The last read before publication checks
//! the open file, but another program can still replace its name. The displaced file is therefore
//! checked again before it can be discarded. A Windows handle excludes writers to the open file.
//! On Unix an existing descriptor can still write after the last comparison.

use std::cell::Cell;
use std::fs::{self, File, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use precision_resource_bounds::ResourceBounds;
use tempfile::TempPath;

use super::attributes::{NotCarried, stage_over};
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
use crate::tree::error::{FileChangeError, FileChangeRefusal, ReadError};
use crate::tree::held_file::{is_denial, refusal, wait_out_holders};
use crate::tree::held_file_wait::HeldFileWait;

#[cfg(windows)]
use crate::constants::ERROR_ACCESS_DENIED;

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

/// The steps of a change that a test takes the place of.
#[derive(Clone, Copy)]
struct Steps<'steps> {
    /// Runs after the look that decides and before the name changes.
    between: &'steps dyn Fn(),
    /// The step of the system that puts a file under a name and sets the other aside.
    exchange: &'steps Exchange,
    /// Runs while the name is vacant, between the two moves of a system without that step.
    vacated: &'steps dyn Fn(),
    /// Makes the file that takes the place of the one opened for comparison.
    stage: &'steps Stage,
}

/// The step that makes the file that takes the place of another, with what that one holds beside its content.
type Stage = dyn Fn(&File, &Path, &[u8]) -> io::Result<(TempPath, NotCarried)>;

impl Steps<'_> {
    fn of_the_system() -> Self {
        Self {
            between: &|| {},
            exchange: &exchange,
            vacated: &|| {},
            stage: &stage_over,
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

/// Each attempt stages and flushes anew, so what it carries is that of this attempt.
fn publish(
    target: &Path,
    replacement: Option<&[u8]>,
    bounds: &ResourceBounds,
    wait: &mut HeldFileWait,
    judge: Judge<'_>,
    steps: Steps<'_>,
) -> Result<Step, FileChangeError> {
    let staged_path = Cell::default();
    let proposal = proposal_of(target);
    wait_out_holders(target, &staged_path, replacement.is_some(), wait, || {
        withdraw_proposal(target)?;
        staged_path.set(None);
        match attempt(target, bounds, judge, replacement, &staged_path, steps) {
            Err(error) if unsettled(target)? => Ok(Ok(Step::Interrupted(error))),
            outcome => {
                // A program that holds the proposal is the holder to name.
                if proposal.symlink_metadata().is_ok() {
                    staged_path.set(Some(proposal.clone()));
                }
                outcome
            }
        }
    })?
}

/// Removes the proposal that a failed attempt left beside a name that still has its file.
///
/// A program that holds it is waited for like a holder of the file.
fn withdraw_proposal(target: &Path) -> io::Result<()> {
    if target.symlink_metadata().is_err() || unsettled(target)? {
        return Ok(());
    }
    match fs::remove_file(proposal_of(target)) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        outcome => outcome,
    }
}

/// Reopens the target on each attempt and compares its bytes just before publication.
///
/// The file that is to take its place is written before the decisive look, which leaves little time between that
/// look and the change of the name.
/// `staged_path` receives it.
fn attempt(
    target: &Path,
    bounds: &ResourceBounds,
    judge: Judge<'_>,
    replacement: Option<&[u8]>,
    staged_path: &Cell<Option<PathBuf>>,
    steps: Steps<'_>,
) -> io::Result<Result<Step, FileChangeError>> {
    let guard = match open_guard(target) {
        Ok(guard) => Some(guard),
        Err(error) if error.kind() == io::ErrorKind::NotFound => None,
        Err(error) if is_denial(target, &error) => return Err(error),
        Err(error) => return Ok(Err(ReadError::Io(error).into())),
    };
    // A file that cannot be replaced is still looked at: one that the change refuses is told as such.
    let staged = match (&guard, replacement) {
        (_, None) => Ok(None),
        (None, Some(bytes)) => stage(target, bytes).map(Some),
        (Some(file), Some(bytes)) => stage_in_place_of(file, target, bytes, steps).map(Some),
    };
    if let Ok(Some(file)) = &staged {
        staged_path.set(Some(file.to_path_buf()));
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
    let mut staged = staged?;
    (steps.between)();
    let step = match (guard, staged.as_mut()) {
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
                steps.vacated,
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

/// The file that takes the place of `target`, opened as `file`, holding `bytes`.
fn stage_in_place_of(
    file: &File,
    target: &Path,
    bytes: &[u8],
    steps: Steps<'_>,
) -> io::Result<TempPath> {
    // The moves of a replacement would take the place of a read-only file all the same.
    refuse_read_only(file)?;
    let (staged, left) = (steps.stage)(file, target, bytes)?;
    tell_what_is_not_carried(target, &left);
    Ok(staged)
}

/// Refuses the replacement of a read-only file, which the moves of a replacement would not refuse.
#[cfg(windows)]
fn refuse_read_only(file: &File) -> io::Result<()> {
    if file.metadata()?.permissions().readonly() {
        return Err(io::Error::from_raw_os_error(ERROR_ACCESS_DENIED));
    }
    Ok(())
}

/// The mode of a file does not forbid its replacement on this system.
#[cfg(not(windows))]
#[expect(
    clippy::unnecessary_wraps,
    reason = "the check of every system has one signature, and another one can fail"
)]
fn refuse_read_only(_file: &File) -> io::Result<()> {
    Ok(())
}

/// Warns once that a replacement keeps less than its file held beside the content.
fn tell_what_is_not_carried(target: &Path, left: &NotCarried) {
    static TOLD: AtomicBool = AtomicBool::new(false);
    if !left.is_nothing() && !TOLD.swap(true, Ordering::Relaxed) {
        tracing::warn!(
            path = %target.display(),
            "a replaced file keeps its access rights, but not {left}"
        );
    }
}

/// Refuses, before anything is recorded, a file that its replacement could not take the place of for its rights.
///
/// The steps of a change are played on an empty file, which is then removed.
/// A file that does not exist, a link and a read-only file are left to the change itself, and so is a file that a
/// program holds.
///
/// # Errors
///
/// [`FileChangeRefusal::RightsNotCarried`](crate::tree::FileChangeRefusal::RightsNotCarried) or
/// [`FileChangeRefusal::Denied`](crate::tree::FileChangeRefusal::Denied) inside the error,
/// and the errors of the file system.
pub fn check_replaceable(path: &Path) -> io::Result<()> {
    let target = existing_target(path)?;
    match target.symlink_metadata() {
        Ok(entry) if entry.is_file() && !is_refused_as_read_only(&entry) => {}
        Ok(_) => return Ok(()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error),
    }
    let tried = open_guard(&target).and_then(|file| stage_over(&file, &target, &[]).map(drop));
    match tried {
        Err(error) if is_denial(&target, &error) => {
            let refused = refusal(&target, None, true, error);
            match FileChangeRefusal::carried_by(&refused) {
                // A held file is waited for by the change.
                Some(FileChangeRefusal::HeldOpen { .. }) => Ok(()),
                _ => Err(refused),
            }
        }
        tried => tried,
    }
}

/// Whether the change refuses the file for its read-only attribute.
fn is_refused_as_read_only(entry: &fs::Metadata) -> bool {
    cfg!(windows) && entry.permissions().readonly()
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
