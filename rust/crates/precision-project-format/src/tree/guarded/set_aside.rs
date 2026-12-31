//! The files a change sets aside, and what becomes of each.
//!
//! A file set aside goes when its content is one the change accepts to lose or writes.
//! Otherwise it goes back under its name, or stays beside it when the name holds yet another version.

use std::cell::Cell;
use std::ffi::OsString;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use precision_resource_bounds::ResourceBounds;

use super::change::{open_guard, read_present};
use super::displaced::Displaced;
use super::file_change::FileChange;
use super::judge::Judge;
use super::rename::publish_private;
use super::replace::{exchange, take_place};
use crate::constants::{
    ASIDE_BACK_SUFFIX, ASIDE_SUFFIX, EXCHANGED_SUFFIX, KEPT_SUFFIX, PROPOSAL_SUFFIX,
};
use crate::tree::bounded_read::read_opened;
use crate::tree::error::{FileChangeError, ReadError, RestorationRefused};
use crate::tree::held_file::wait_out_holders;
use crate::tree::held_file_wait::HeldFileWait;

/// The name under which a change of `target` sets aside the file it takes the place of.
pub(super) fn aside_of(target: &Path) -> PathBuf {
    beside(target, ASIDE_SUFFIX)
}

/// A staged file that an exclusive move has not yet published.
pub(super) fn proposal_of(target: &Path) -> PathBuf {
    beside(target, PROPOSAL_SUFFIX)
}

/// The displaced file of a replacement.
pub(super) fn exchanged_of(target: &Path) -> PathBuf {
    beside(target, EXCHANGED_SUFFIX)
}

/// Whether a failed publication left a version to inspect before any retry.
///
/// A proposal beside a name that still has its file is one of this change, which the next attempt withdraws.
pub(super) fn unsettled(target: &Path) -> io::Result<bool> {
    Ok(present(&aside_of(target))?
        || present(&exchanged_of(target))?
        || (present(&proposal_of(target))? && !present(target)?))
}

/// The name of `target` with `suffix`, in the same directory.
fn beside(target: &Path, suffix: &str) -> PathBuf {
    let mut name = OsString::from(target.as_os_str());
    name.push(suffix);
    PathBuf::from(name)
}

/// Preview the same order as settlement, without taking a guard that would clean up a directory.
pub(super) fn preview(
    target: &Path,
    judge: Judge<'_>,
    bounds: &ResourceBounds,
    wait: &mut HeldFileWait,
) -> Result<Option<Vec<u8>>, FileChangeError> {
    let mut current = read_present(target, bounds, wait)?;
    let spares = [(exchanged_of(target), true), (aside_of(target), false)];
    // The same order as settlement: a stopped restoration first.
    let mut finished = None;
    let back = Displaced::inspection_path(&beside(target, ASIDE_BACK_SUFFIX))?;
    if metadata(&back)?.is_some_and(|entry| entry.is_file())
        && let Some(saved) = read_present(&back, bounds, wait)?
    {
        let mut source = None;
        for (spare, _) in &spares {
            let path = Displaced::inspection_path(spare)?;
            if present(&path)? {
                source = Some((spare, path));
                break;
            }
        }
        match (&current, source) {
            (None, Some((spare, path))) if judge.may_go(&saved) => {
                current = read_present(&path, bounds, wait)?;
                finished = Some(spare.clone());
            }
            (None, Some(_)) => current = Some(saved),
            (Some(bytes), None) if (judge.wrote)(Some(bytes)) && !judge.may_go(&saved) => {
                current = Some(saved);
            }
            _ => {}
        }
    }
    for (spare, replacement) in spares {
        if finished.as_ref() == Some(&spare) {
            continue;
        }
        let path = Displaced::inspection_path(&spare)?;
        if !metadata(&path)?.is_some_and(|entry| entry.is_file()) {
            continue;
        }
        let Some(saved) = read_present(&path, bounds, wait)? else {
            continue;
        };
        let restore = match &current {
            Some(bytes) => (judge.wrote)(Some(bytes)) && !judge.may_go(&saved),
            None => !replacement || pending_proposal(target, judge, bounds, wait)?,
        };
        if restore {
            current = Some(saved);
        }
    }
    Ok(current)
}

/// Only the proposed post-image can witness a stopped exclusive move.
fn pending_proposal(
    target: &Path,
    judge: Judge<'_>,
    bounds: &ResourceBounds,
    wait: &mut HeldFileWait,
) -> Result<bool, FileChangeError> {
    let proposal = proposal_of(target);
    Ok(metadata(&proposal)?.is_some_and(|entry| entry.is_file())
        && read_present(&proposal, bounds, wait)?.is_some_and(|bytes| (judge.wrote)(Some(&bytes))))
}

/// Judges every file that a change of `target` set aside and did not judge, after a stopped process.
///
/// Returns where a version stays beside the name, when the name holds another one.
///
/// # Errors
///
/// The errors of reading and moving the files.
pub(super) fn settle(
    target: &Path,
    judge: Judge<'_>,
    bounds: &ResourceBounds,
    wait: &mut HeldFileWait,
) -> Result<Option<PathBuf>, FileChangeError> {
    // A stopped restoration is looked at first: its backup is the only sign of it.
    // The backup also goes first, otherwise trying to restore again would always find that name taken.
    let reservation = Displaced::existing(&beside(target, ASIDE_BACK_SUFFIX))?;
    if let Some(kept) = settle_probe(&reservation, target, judge, bounds, wait)? {
        return Ok(Some(kept));
    }
    if let Some(kept) = settle_restoration(reservation.path(), target, judge, bounds, wait)? {
        return Ok(Some(kept));
    }
    drop(reservation);
    if let Some(kept) = settle_replacement(target, judge, bounds, wait)? {
        return Ok(Some(kept));
    }
    let displaced = Displaced::existing(&aside_of(target))?;
    if let Some(kept) = settle_probe(&displaced, target, judge, bounds, wait)? {
        return Ok(Some(kept));
    }
    let aside = displaced.path();
    if is_link(aside)? {
        return keep(aside, target).map(Some);
    }
    if !present(aside)? {
        return Ok(None);
    }
    if !present(target)? && restore(aside, target, wait)? {
        tracing::warn!(target = %target.display(), "restored a file after an interrupted change");
        return Ok(None);
    }
    match judge_aside(target, aside, judge, bounds, wait)? {
        FileChange::SetAside { kept } => Ok(Some(kept)),
        _ => Ok(None),
    }
}

/// Finishes a restoration that stopped, from what its backup `back` holds.
///
/// The backup receives what the name held when the version that goes back takes it.
/// The spare name that version waited under is vacant once it has the name.
fn settle_restoration(
    back: &Path,
    target: &Path,
    judge: Judge<'_>,
    bounds: &ResourceBounds,
    wait: &mut HeldFileWait,
) -> Result<Option<PathBuf>, FileChangeError> {
    if is_link(back)? {
        return keep(back, target).map(Some);
    }
    let Some(saved) = read_present(back, bounds, wait)? else {
        return Ok(None);
    };
    let mut source = None;
    for spare in [exchanged_of(target), aside_of(target)] {
        let slot = Displaced::existing(&spare)?;
        if present(slot.path())? {
            source = Some(slot);
            break;
        }
    }
    match (present(target)?, source) {
        // Stopped with the name vacant. A save made just before the restoration is the newest version.
        (false, Some(source)) => {
            let version = if judge.may_go(&saved) {
                source.path()
            } else {
                back
            };
            restore(version, target, wait)?;
        }
        // Stopped before the backup and the name exchanged: the version that waits in the backup goes back
        // where it came from, and is judged like one a change has just set aside.
        (true, None) if !judge.may_go(&saved) => {
            let current = read_present(target, bounds, wait)?;
            if (judge.wrote)(current.as_deref()) {
                restore(back, &exchanged_of(target), wait)?;
            }
        }
        _ => {}
    }
    if present(back)? && unaccepted(back, |bytes| judge.may_go(bytes), bounds, wait)?.is_some() {
        return keep(back, target).map(Some);
    }
    Ok(None)
}

/// Gives the vacant name `target` to the file at `from`, once a program that holds it lets go within `wait`.
///
/// False when another program has taken the name meanwhile.
fn restore(from: &Path, target: &Path, wait: &mut HeldFileWait) -> Result<bool, FileChangeError> {
    wait_out_holders(
        from,
        &Cell::default(),
        false,
        wait,
        || match publish_private(from, target) {
            Ok(()) => Ok(true),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => Ok(false),
            Err(error) => Err(error),
        },
    )
    .map_err(FileChangeError::Change)
}

/// Settle a stopped replacement. A pending proposal proves that no exclusive publication
/// happened yet. Without it, an absent working file may have been deleted by its owner.
fn settle_replacement(
    target: &Path,
    judge: Judge<'_>,
    bounds: &ResourceBounds,
    wait: &mut HeldFileWait,
) -> Result<Option<PathBuf>, FileChangeError> {
    let displaced = Displaced::existing(&exchanged_of(target))?;
    if let Some(kept) = settle_probe(&displaced, target, judge, bounds, wait)? {
        return Ok(Some(kept));
    }
    let exchanged = displaced.path();
    if is_link(exchanged)? {
        return keep(exchanged, target).map(Some);
    }
    let proposal = proposal_of(target);
    if present(&proposal)? {
        if !pending_proposal(target, judge, bounds, wait)? {
            return keep(&proposal, target).map(Some);
        }
        if !present(target)? && present(exchanged)? {
            restore(exchanged, target, wait)?;
        }
        if unaccepted(&proposal, |bytes| (judge.wrote)(Some(bytes)), bounds, wait)?.is_some() {
            return keep(&proposal, target).map(Some);
        }
    }
    if !present(exchanged)? {
        return Ok(None);
    }
    if !present(target)? {
        // With only hard links a crash can also have interrupted the gap before publication.
        // Leave even the pre-image available for inspection in that case.
        if displaced.uses_directory()
            || unaccepted(exchanged, |bytes| judge.may_go(bytes), bounds, wait)?.is_some()
        {
            return keep(exchanged, target).map(Some);
        }
        return Ok(None);
    }
    match judge_aside(target, exchanged, judge, bounds, wait)? {
        FileChange::SetAside { kept } => Ok(Some(kept)),
        _ => Ok(None),
    }
}

/// A stopped link check never vacated the working name. Preserve unrecognized bytes separately.
fn settle_probe(
    slot: &Displaced,
    target: &Path,
    judge: Judge<'_>,
    bounds: &ResourceBounds,
    wait: &mut HeldFileWait,
) -> Result<Option<PathBuf>, FileChangeError> {
    if let Some(probe) = slot.probe()
        && (is_link(&probe)?
            || unaccepted(&probe, |bytes| judge.may_go(bytes), bounds, wait)?.is_some())
    {
        return keep(&probe, target).map(Some);
    }
    Ok(None)
}

/// Judges the file a change of `target` just set aside; returns the version that is not to be lost.
///
/// Such a version goes back under the name, or is kept beside it.
///
/// # Errors
///
/// The errors of reading and moving the files; the file then stays set aside for the next change.
pub(super) fn judge_aside(
    target: &Path,
    aside: &Path,
    judge: Judge<'_>,
    bounds: &ResourceBounds,
    wait: &mut HeldFileWait,
) -> Result<FileChange, FileChangeError> {
    if is_link(aside)? {
        return Ok(FileChange::SetAside {
            kept: keep(aside, target)?,
        });
    }
    let Some(old) = unaccepted(aside, |bytes| judge.may_go(bytes), bounds, wait)? else {
        return Ok(FileChange::Made);
    };
    restore_or_keep(target, aside, old, judge, bounds, wait)
}

/// Gives the name back to the file set aside, or keeps that file beside a name that another program changed.
fn put_back(
    target: &Path,
    aside: &Path,
    judge: Judge<'_>,
    bounds: &ResourceBounds,
    wait: &mut HeldFileWait,
) -> Result<Option<PathBuf>, FileChangeError> {
    match read_present(target, bounds, wait)? {
        // A missing file is our own change only for a removal. A newer deletion wins.
        None if !(judge.wrote)(None) => keep(aside, target).map(Some),
        None => match publish_private(aside, target) {
            Ok(()) => Ok(None),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                keep(aside, target).map(Some)
            }
            Err(error) => Err(FileChangeError::Change(error)),
        },
        Some(current) if (judge.wrote)(Some(&current)) => {
            let back = beside(target, ASIDE_BACK_SUFFIX);
            let restored = wait_out_holders(target, &Cell::default(), true, wait, || {
                take_place(target, aside, &back, None, &exchange, &|| {})
            })
            .map_err(FileChangeError::Change)?;
            let back = restored.path();
            // Another writer may have changed the name again during restoration.
            if is_link(back)?
                || unaccepted(back, |bytes| (judge.wrote)(Some(bytes)), bounds, wait)?.is_some()
            {
                return keep(back, target).map(Some);
            }
            Ok(None)
        }
        Some(_) => keep(aside, target).map(Some),
    }
}

/// Keeps only the reviewed version under a new name. A save that raced publication is restored
/// under the original name, or preserved separately if a third version already occupies it.
pub(super) fn retain_reviewed(
    target: &Path,
    aside: &Path,
    judge: Judge<'_>,
    bounds: &ResourceBounds,
    wait: &mut HeldFileWait,
) -> Result<FileChange, FileChangeError> {
    if is_link(aside)? {
        return Ok(FileChange::SetAside {
            kept: keep(aside, target)?,
        });
    }
    let Some(actual) = unaccepted(aside, |_| false, bounds, wait)? else {
        return Err(FileChangeError::Change(io::ErrorKind::NotFound.into()));
    };
    if (judge.admits)(Some(&actual)) {
        return Ok(FileChange::Preserved {
            kept: keep(aside, target)?,
        });
    }
    restore_or_keep(target, aside, actual, judge, bounds, wait)
}

/// Returns the actual conflicting content after restoration, or the name under which it stays.
fn restore_or_keep(
    target: &Path,
    aside: &Path,
    actual: Vec<u8>,
    judge: Judge<'_>,
    bounds: &ResourceBounds,
    wait: &mut HeldFileWait,
) -> Result<FileChange, FileChangeError> {
    // A restoration that fails leaves the version under its spare name: the failure says which.
    let restored = put_back(target, aside, judge, bounds, wait).map_err(|failure| {
        let source = match failure {
            FileChangeError::Change(source) | FileChangeError::Read(ReadError::Io(source)) => {
                source
            }
            FileChangeError::Read(refused) => io::Error::other(refused),
        };
        FileChangeError::Change(RestorationRefused::wrap(aside, source))
    })?;
    match restored {
        Some(kept) => Ok(FileChange::SetAside { kept }),
        None => Ok(FileChange::Refused(Some(actual))),
    }
}

/// Gives `file` the first free name under which a version of `target` stays.
fn keep(file: &Path, target: &Path) -> Result<PathBuf, FileChangeError> {
    let mut kept = beside(target, KEPT_SUFFIX);
    let mut number = 1_u64;
    loop {
        match publish_private(file, &kept) {
            Ok(()) => {
                tracing::warn!(kept = %kept.display(), "a version of another program is kept beside its name");
                return Ok(kept);
            }
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                number += 1;
                kept = beside(target, &format!("{KEPT_SUFFIX}-{number}"));
            }
            Err(error) => return Err(FileChangeError::Change(error)),
        }
    }
}

/// Discards a displaced file only after checking its bytes under a fresh guard on every attempt.
///
/// The original guard can refer to a different file when another program saved by renaming.
fn unaccepted(
    path: &Path,
    may_discard: impl Fn(&[u8]) -> bool,
    bounds: &ResourceBounds,
    wait: &mut HeldFileWait,
) -> Result<Option<Vec<u8>>, FileChangeError> {
    wait_out_holders(path, &Cell::default(), false, wait, || {
        let file = match open_guard(path) {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Ok(None)),
            Err(error) => return Err(error),
        };
        let content = match read_opened(&file, bounds) {
            Ok(content) => content,
            Err(ReadError::Io(error)) => return Err(error),
            Err(error) => return Ok(Err(FileChangeError::Read(error))),
        };
        if !may_discard(&content) {
            return Ok(Ok(Some(content)));
        }
        match fs::remove_file(path) {
            Ok(()) => Ok(Ok(None)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Ok(None)),
            Err(error) => Err(error),
        }
    })
    .map_err(FileChangeError::Change)?
}

/// Whether something holds the name `path`, a link included.
fn present(path: &Path) -> io::Result<bool> {
    Ok(metadata(path)?.is_some())
}

/// Inspect the name itself. Following a dangling link would confuse it with a free name.
fn is_link(path: &Path) -> io::Result<bool> {
    Ok(metadata(path)?.is_some_and(|entry| entry.is_symlink()))
}

fn metadata(path: &Path) -> io::Result<Option<fs::Metadata>> {
    match path.symlink_metadata() {
        Ok(entry) => Ok(Some(entry)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}
