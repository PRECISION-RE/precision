//! What a guarded change keeps when another program changes the file between the look and the change.

use std::cell::Cell;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use precision_resource_bounds::ResourceBounds;
use tempfile::TempDir;

use super::super::attributes::stage_over;
use super::super::file_change::FileChange;
use super::super::replace::{Exchange, exchange};
#[cfg(windows)]
use super::settle_set_aside;
use super::{Prior, Steps, change_with};
#[cfg(windows)]
use crate::tree::error::FileChangeError;
use crate::tree::held_file_wait::HeldFileWait;

/// Content the change expects to replace.
const BEFORE: &[u8] = b"content the change replaces";
/// Content the change writes.
const AFTER: &[u8] = b"content the change writes";
/// Content another program writes.
const OUTSIDE: &[u8] = b"content written by another program";

fn directory_with(content: Option<&[u8]>) -> (TempDir, PathBuf) {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("1000.jsonl");
    if let Some(content) = content {
        fs::write(&path, content).unwrap();
    }
    (directory, path)
}

fn names_in(directory: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(directory)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

/// Changes `path` to `replacement` over `accepted` alone, with `between` run after the look that decides.
fn change_beside(
    path: &Path,
    replacement: Option<&[u8]>,
    accepted: Option<&[u8]>,
    between: &dyn Fn(),
    exchange: &Exchange,
) -> FileChange {
    change_with(
        path,
        replacement,
        &ResourceBounds::default(),
        &mut HeldFileWait::default(),
        Prior::Admit(&|found| found == accepted),
        Steps {
            between,
            exchange,
            vacated: &|| {},
            stage: &stage_over,
        },
    )
    .unwrap()
}

/// Writes a file as git does: the name loses its file, then a new one is created.
fn remove_and_create(path: &Path) {
    fs::remove_file(path).unwrap();
    fs::write(path, OUTSIDE).unwrap();
}

/// Writes a file as an editor that saves by a rename does.
fn rename_over(path: &Path) {
    let written = path.with_extension("saved");
    fs::write(&written, OUTSIDE).unwrap();
    fs::rename(&written, path).unwrap();
}

/// Moves a file away, then writes a new one under its name.
fn rename_away_and_create(path: &Path) {
    fs::rename(path, path.with_extension("away")).unwrap();
    fs::write(path, OUTSIDE).unwrap();
}

#[test]
fn a_file_replaced_by_its_name_between_the_look_and_the_change_keeps_what_replaced_it() {
    let ways: [fn(&Path); 3] = [remove_and_create, rename_over, rename_away_and_create];
    for way in ways {
        for replacement in [Some(AFTER), None] {
            let (_directory, path) = directory_with(Some(BEFORE));
            let done = Cell::new(false);

            let change = change_beside(
                &path,
                replacement,
                Some(BEFORE),
                &|| {
                    if !done.replace(true) {
                        way(&path);
                    }
                },
                &exchange,
            );

            assert_eq!(change, FileChange::Refused(Some(OUTSIDE.to_vec())));
            assert_eq!(fs::read(&path).unwrap(), OUTSIDE);
        }
    }
}

#[test]
fn a_file_removed_between_the_look_and_the_change_stays_removed() {
    let (directory, path) = directory_with(Some(BEFORE));

    let change = change_beside(
        &path,
        Some(AFTER),
        Some(BEFORE),
        &|| {
            if path.exists() {
                fs::remove_file(&path).unwrap();
            }
        },
        &exchange,
    );

    assert_eq!(change, FileChange::Refused(None));
    assert_eq!(names_in(directory.path()), [] as [String; 0]);
}

#[test]
fn a_file_created_between_the_look_and_the_creation_is_kept() {
    let (directory, path) = directory_with(None);

    let change = change_beside(
        &path,
        Some(AFTER),
        None,
        &|| {
            if !path.exists() {
                fs::write(&path, OUTSIDE).unwrap();
            }
        },
        &exchange,
    );

    assert_eq!(change, FileChange::Refused(Some(OUTSIDE.to_vec())));
    assert_eq!(fs::read(&path).unwrap(), OUTSIDE);
    assert_eq!(names_in(directory.path()), ["1000.jsonl"]);
}

#[test]
fn a_change_leaves_no_file_but_the_one_it_writes() {
    for unsupported in [false, true] {
        let (directory, path) = directory_with(Some(BEFORE));
        let fallback = |_: &Path, _: &Path, _: &Path| Ok::<bool, io::Error>(false);
        let step: &Exchange = if unsupported { &fallback } else { &exchange };

        let replaced = change_beside(&path, Some(AFTER), Some(BEFORE), &|| {}, step);
        assert_eq!(replaced, FileChange::Made);
        assert_eq!(fs::read(&path).unwrap(), AFTER);
        assert_eq!(names_in(directory.path()), ["1000.jsonl"]);

        let removed = change_beside(&path, None, Some(AFTER), &|| {}, step);
        assert_eq!(removed, FileChange::Made);
        assert_eq!(names_in(directory.path()), [] as [String; 0]);
    }
}

#[test]
fn a_file_system_without_the_step_still_keeps_what_replaced_the_name() {
    let (directory, path) = directory_with(Some(BEFORE));
    let done = Cell::new(false);
    let fallback = |_: &Path, _: &Path, _: &Path| Ok::<bool, io::Error>(false);

    let change = change_beside(
        &path,
        Some(AFTER),
        Some(BEFORE),
        &|| {
            if !done.replace(true) {
                rename_over(&path);
            }
        },
        &fallback,
    );

    assert_eq!(change, FileChange::Refused(Some(OUTSIDE.to_vec())));
    assert_eq!(fs::read(&path).unwrap(), OUTSIDE);
    assert_eq!(names_in(directory.path()), ["1000.jsonl"]);
}

#[test]
fn the_staged_file_is_written_before_the_look_that_decides() {
    let (directory, path) = directory_with(Some(BEFORE));
    let staged_at_each_look = std::cell::RefCell::new(Vec::new());

    change_with(
        &path,
        Some(AFTER),
        &ResourceBounds::default(),
        &mut HeldFileWait::default(),
        Prior::Admit(&|found| {
            let staged: Vec<Vec<u8>> = names_in(directory.path())
                .iter()
                .filter(|name| name.starts_with(".precision-"))
                .map(|name| fs::read(directory.path().join(name)).unwrap())
                .collect();
            staged_at_each_look.borrow_mut().push(staged);
            found == Some(BEFORE)
        }),
        Steps {
            between: &|| {},
            exchange: &exchange,
            vacated: &|| {},
            stage: &stage_over,
        },
    )
    .unwrap();

    // The first look, then the one that decides; the judgment of the file set aside asks once more.
    let looks = staged_at_each_look.into_inner();
    assert_eq!(looks[..2], [vec![], vec![AFTER.to_vec()]]);
}

#[cfg(windows)]
#[test]
fn no_program_can_open_the_file_to_write_it_between_the_look_and_the_change() {
    let (_directory, path) = directory_with(Some(BEFORE));
    let refused = Cell::new(false);

    let change = change_beside(
        &path,
        Some(AFTER),
        Some(BEFORE),
        &|| refused.set(fs::OpenOptions::new().write(true).open(&path).is_err()),
        &exchange,
    );

    assert!(refused.get());
    assert_eq!(change, FileChange::Made);
}

#[cfg(unix)]
#[test]
fn a_writer_in_place_between_the_look_and_the_change_keeps_what_it_wrote() {
    for replacement in [Some(AFTER), None] {
        let (_directory, path) = directory_with(Some(BEFORE));

        let change = change_beside(
            &path,
            replacement,
            Some(BEFORE),
            &|| fs::write(&path, OUTSIDE).unwrap(),
            &exchange,
        );

        assert_eq!(change, FileChange::Refused(Some(OUTSIDE.to_vec())));
        assert_eq!(fs::read(&path).unwrap(), OUTSIDE);
    }
}

#[test]
fn a_save_after_the_last_comparison_is_restored_even_during_a_human_choice() {
    for replacement in [Some(AFTER), None] {
        let (directory, path) = directory_with(Some(BEFORE));
        let result = change_with(
            &path,
            replacement,
            &ResourceBounds::default(),
            &mut HeldFileWait::default(),
            Prior::Retain(Some(BEFORE)),
            Steps {
                between: &|| rename_over(&path),
                exchange: &exchange,
                vacated: &|| {},
                stage: &stage_over,
            },
        )
        .unwrap();
        assert_eq!(result, FileChange::Refused(Some(OUTSIDE.to_vec())));
        assert_eq!(fs::read(&path).unwrap(), OUTSIDE);
        assert_eq!(names_in(directory.path()), ["1000.jsonl"]);
    }
}

#[test]
fn a_failed_move_must_judge_the_displaced_save_even_when_the_name_now_holds_the_post_image() {
    let (directory, path) = directory_with(Some(BEFORE));
    let interrupted = |target: &Path, _: &Path, _: &Path| {
        fs::rename(target, super::aside_of(target))?;
        fs::write(target, AFTER)?;
        Err(io::Error::from(io::ErrorKind::AlreadyExists))
    };
    let result = change_beside(
        &path,
        Some(AFTER),
        Some(BEFORE),
        &|| rename_over(&path),
        &interrupted,
    );
    assert_eq!(result, FileChange::Refused(Some(OUTSIDE.to_vec())));
    assert_eq!(fs::read(&path).unwrap(), OUTSIDE);
    assert_eq!(names_in(directory.path()), ["1000.jsonl"]);
}

#[test]
fn a_removal_after_publication_wins_even_before_the_judgment_of_the_displaced_save() {
    let (directory, path) = directory_with(Some(BEFORE));
    let publish_then_delete = |target: &Path, staged: &Path, spare: &Path| {
        fs::rename(target, spare)?;
        fs::rename(staged, target)?;
        fs::remove_file(target)?;
        Ok(true)
    };

    let result = change_beside(
        &path,
        Some(AFTER),
        Some(BEFORE),
        &|| rename_over(&path),
        &publish_then_delete,
    );

    let FileChange::SetAside { kept } = result else {
        panic!("the concurrent save must stay beside the deleted file: {result:?}");
    };
    assert!(!path.exists());
    assert_eq!(fs::read(kept).unwrap(), OUTSIDE);
    assert_eq!(names_in(directory.path()), ["1000.jsonl.precision-kept"]);
}

#[cfg(windows)]
#[test]
fn a_retry_does_not_carry_a_stream_inherited_by_the_failed_replacement() {
    use crate::constants::ERROR_UNABLE_TO_MOVE_REPLACEMENT_2;

    fn stream(path: &Path) -> PathBuf {
        let mut name = path.as_os_str().to_owned();
        name.push(":revision");
        name.into()
    }

    let (_directory, path) = directory_with(Some(BEFORE));
    fs::write(stream(&path), b"new revision").unwrap();
    let first = Cell::new(true);
    let interrupted = move |target: &Path, staged: &Path, spare: &Path| {
        if first.replace(false) {
            // ReplaceFileW error 1177 leaves a sibling that has inherited named streams.
            fs::write(stream(staged), b"stale revision")?;
            return Err(io::Error::from_raw_os_error(
                ERROR_UNABLE_TO_MOVE_REPLACEMENT_2,
            ));
        }
        exchange(target, staged, spare)
    };
    let result = change_beside(&path, Some(AFTER), Some(BEFORE), &|| {}, &interrupted);
    assert_eq!(result, FileChange::Made);
    assert_eq!(fs::read(stream(&path)).unwrap(), b"new revision");
}

#[test]
fn the_two_step_writer_leaves_no_evidence_of_a_gap_after_successful_publication() {
    use super::{Judge, Step, attempt, settle_set_aside};

    let (directory, path) = directory_with(Some(BEFORE));
    let bounds = ResourceBounds::default();
    let mut wait = HeldFileWait::default();
    let admits = |content: Option<&[u8]>| content == Some(BEFORE);
    let wrote = |content: Option<&[u8]>| content == Some(AFTER);
    let step = attempt(
        &path,
        &bounds,
        Judge {
            admits: &admits,
            wrote: &wrote,
        },
        Some(AFTER),
        &Cell::default(),
        Steps {
            between: &|| {},
            exchange: &|_, _, _| Ok(false),
            vacated: &|| {},
            stage: &stage_over,
        },
    )
    .unwrap()
    .unwrap();
    assert!(matches!(step, Step::Moved(_, _)));
    assert_eq!(fs::read(&path).unwrap(), AFTER);
    drop(step);
    fs::remove_file(&path).unwrap();

    let kept = settle_set_aside(&path, &bounds, &mut wait, admits, wrote).unwrap();

    assert!(!path.exists());
    if let Some(copy) = kept {
        assert_eq!(fs::read(copy).unwrap(), BEFORE);
    } else {
        assert_eq!(names_in(directory.path()), [] as [String; 0]);
    }
}

/// The directory as the next opening finds it: the leftovers swept, then what the change set aside judged.
#[cfg(windows)]
fn reopen(directory: &Path, path: &Path) -> Option<PathBuf> {
    crate::tree::durable_file::remove_leftovers(directory).unwrap();
    settle_set_aside(
        path,
        &ResourceBounds::default(),
        &mut HeldFileWait::default(),
        |found| found == Some(BEFORE),
        |found| found == Some(AFTER),
    )
    .unwrap()
}

#[cfg(windows)]
#[test]
fn a_change_stopped_with_its_name_vacant_is_taken_back_at_the_next_opening() {
    let (directory, path) = directory_with(Some(BEFORE));
    // The file that held the name is moved aside, and the new one has not taken it.
    let stopped = |target: &Path, _: &Path, spare: &Path| -> io::Result<bool> {
        fs::rename(target, spare)?;
        panic!("the process stops here");
    };

    let unwound = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        change_beside(&path, Some(AFTER), Some(BEFORE), &|| {}, &stopped)
    }));

    assert!(unwound.is_err());
    assert!(!path.exists());
    assert_eq!(reopen(directory.path(), &path), None);
    assert_eq!(fs::read(&path).unwrap(), BEFORE);
    assert_eq!(names_in(directory.path()), ["1000.jsonl"]);
}

#[cfg(windows)]
#[test]
fn a_restoration_that_is_refused_names_where_the_other_version_is() {
    use std::os::windows::fs::OpenOptionsExt;
    use std::rc::Rc;

    use crate::constants::FILE_SHARE_READ;

    let (directory, path) = directory_with(Some(BEFORE));
    let holder = Rc::new(std::cell::RefCell::new(None));
    let taken = Rc::clone(&holder);
    // The new file takes the name, then a program takes hold of it without sharing its deletion.
    let publish_then_hold = move |target: &Path, staged: &Path, spare: &Path| {
        fs::rename(target, spare)?;
        fs::rename(staged, target)?;
        let held = fs::OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_READ)
            .open(target)?;
        *taken.borrow_mut() = Some(held);
        Ok(true)
    };

    let error = change_with(
        &path,
        Some(AFTER),
        &ResourceBounds::default(),
        &mut HeldFileWait::default(),
        Prior::Admit(&|found| found == Some(BEFORE)),
        Steps {
            between: &|| rename_over(&path),
            exchange: &publish_then_hold,
            vacated: &|| {},
            stage: &stage_over,
        },
    )
    .unwrap_err();

    let message = std::iter::successors(Some(&error as &dyn std::error::Error), |&cause| {
        cause.source()
    })
    .map(ToString::to_string)
    .collect::<Vec<_>>()
    .join(": ");
    assert!(
        message.contains("1000.jsonl.precision-exchanged"),
        "{message}"
    );
    drop(holder.borrow_mut().take());
    assert_eq!(reopen(directory.path(), &path), None);
    assert_eq!(fs::read(&path).unwrap(), OUTSIDE);
}

#[test]
fn a_file_another_program_creates_while_the_name_is_vacant_is_kept() {
    let (directory, path) = directory_with(Some(BEFORE));

    let change = change_with(
        &path,
        Some(AFTER),
        &ResourceBounds::default(),
        &mut HeldFileWait::default(),
        Prior::Admit(&|found| found == Some(BEFORE)),
        Steps {
            between: &|| {},
            exchange: &|_, _, _| Ok(false),
            vacated: &|| fs::write(&path, OUTSIDE).unwrap(),
            stage: &stage_over,
        },
    )
    .unwrap();

    assert_eq!(change, FileChange::Refused(Some(OUTSIDE.to_vec())));
    assert_eq!(fs::read(&path).unwrap(), OUTSIDE);
    assert_eq!(names_in(directory.path()), ["1000.jsonl"]);
}

/// Every message of `error` and of its causes.
#[cfg(windows)]
fn chain(error: &dyn std::error::Error) -> String {
    std::iter::successors(Some(error), |&cause| cause.source())
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join(": ")
}

/// Changes `path` from the original to the replacement with `steps` over those of the system.
#[cfg(windows)]
fn change_with_steps(path: &Path, steps: Steps<'_>) -> Result<FileChange, FileChangeError> {
    change_with(
        path,
        Some(AFTER),
        &ResourceBounds::default(),
        &mut HeldFileWait::default(),
        Prior::Admit(&|found| found == Some(BEFORE)),
        steps,
    )
}

/// A handle on `path` that shares its reading and not its deletion, as a scanner holds a new file.
#[cfg(windows)]
fn hold_as_a_scanner(path: &Path) -> io::Result<fs::File> {
    use std::os::windows::fs::OpenOptionsExt;

    use crate::constants::FILE_SHARE_READ;

    fs::OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ)
        .open(path)
}

#[cfg(windows)]
#[test]
fn a_holder_of_the_proposal_is_waited_for_and_the_change_is_made() {
    use std::rc::Rc;
    use std::thread;
    use std::time::Duration;

    /// Time the scanner keeps its handle, well within what a change waits.
    const SCANNED: Duration = Duration::from_millis(100);

    let (directory, path) = directory_with(Some(BEFORE));
    let publications = Rc::new(Cell::new(0_u32));
    let counted = Rc::clone(&publications);
    // The scanner takes the new file under its proposal name, and lets go a moment later.
    let scanned = move |_: &Path, source: &Path, _: &Path| {
        counted.set(counted.get() + 1);
        if counted.get() == 1 {
            let held = hold_as_a_scanner(source)?;
            thread::spawn(move || {
                thread::sleep(SCANNED);
                drop(held);
            });
        }
        Ok(false)
    };

    let change = change_with_steps(
        &path,
        Steps {
            between: &|| {},
            exchange: &scanned,
            vacated: &|| {},
            stage: &stage_over,
        },
    )
    .unwrap();

    assert_eq!(change, FileChange::Made);
    // Refused once, then made: nothing is published while the proposal is held.
    assert_eq!(publications.get(), 2);
    assert_eq!(fs::read(&path).unwrap(), AFTER);
    assert_eq!(names_in(directory.path()), ["1000.jsonl"]);
}

#[cfg(windows)]
#[test]
fn a_proposal_that_stays_held_is_named_as_the_held_file() {
    use std::cell::RefCell;
    use std::rc::Rc;

    let (directory, path) = directory_with(Some(BEFORE));
    let held = Rc::new(RefCell::new(None));
    let taken = Rc::clone(&held);
    let scanned = move |_: &Path, source: &Path, _: &Path| {
        if taken.borrow().is_none() {
            *taken.borrow_mut() = Some(hold_as_a_scanner(source)?);
        }
        Ok(false)
    };

    let error = change_with_steps(
        &path,
        Steps {
            between: &|| {},
            exchange: &scanned,
            vacated: &|| {},
            stage: &stage_over,
        },
    )
    .unwrap_err();

    let message = chain(&error);
    assert!(
        message.contains("1000.jsonl.precision-proposed"),
        "{message}"
    );
    assert!(message.contains("close that program"), "{message}");
    assert_eq!(fs::read(&path).unwrap(), BEFORE);
    drop(held.borrow_mut().take());
    assert_eq!(reopen(directory.path(), &path), None);
    assert_eq!(names_in(directory.path()), ["1000.jsonl"]);
}

#[cfg(windows)]
#[test]
fn a_restoration_whose_read_is_refused_names_where_the_other_version_is() {
    use std::os::windows::fs::OpenOptionsExt;
    use std::rc::Rc;

    let (directory, path) = directory_with(Some(BEFORE));
    let holder = Rc::new(std::cell::RefCell::new(None));
    let taken = Rc::clone(&holder);
    // The new file takes the name, then a program takes hold of it and shares nothing.
    let publish_then_hold = move |target: &Path, staged: &Path, spare: &Path| {
        fs::rename(target, spare)?;
        fs::rename(staged, target)?;
        let held = fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(target)?;
        *taken.borrow_mut() = Some(held);
        Ok(true)
    };

    let error = change_with_steps(
        &path,
        Steps {
            between: &|| rename_over(&path),
            exchange: &publish_then_hold,
            vacated: &|| {},
            stage: &stage_over,
        },
    )
    .unwrap_err();

    let message = chain(&error);
    assert!(
        message.contains("1000.jsonl.precision-exchanged"),
        "{message}"
    );
    drop(holder.borrow_mut().take());
    assert_eq!(reopen(directory.path(), &path), None);
    assert_eq!(fs::read(&path).unwrap(), OUTSIDE);
}

#[cfg(windows)]
#[test]
fn a_refused_second_name_that_no_holder_explains_leaves_the_content_to_be_written() {
    use std::os::windows::fs::MetadataExt;

    use super::super::attributes::stage_over_with;

    /// The refusal of a folder of the cloud files interface, of a right, and of a full volume of names.
    const REFUSALS: [i32; 3] = [396, 5, 1142];
    /// The attribute of a file the shell does not list.
    const HIDDEN: u32 = 0x2;

    for code in REFUSALS {
        let (directory, path) = directory_with(Some(BEFORE));
        let hidden = std::process::Command::new("attrib")
            .arg("+h")
            .arg(&path)
            .status()
            .unwrap();
        assert!(hidden.success());
        let refused = move |file: &fs::File, target: &Path, bytes: &[u8]| {
            stage_over_with(file, target, bytes, &|_| Ok(()), &move |_, _| {
                Err(io::Error::from_raw_os_error(code))
            })
        };

        let change = change_with_steps(
            &path,
            Steps {
                between: &|| {},
                exchange: &exchange,
                vacated: &|| {},
                stage: &refused,
            },
        )
        .unwrap();

        assert_eq!(change, FileChange::Made, "{code}");
        assert_eq!(fs::read(&path).unwrap(), AFTER, "{code}");
        assert_ne!(fs::metadata(&path).unwrap().file_attributes() & HIDDEN, 0);
        assert_eq!(names_in(directory.path()), ["1000.jsonl"], "{code}");
    }
}

/// What `icacls` prints of the access rights of `path`, without the path itself.
#[cfg(windows)]
fn rights(path: &Path) -> String {
    let output = std::process::Command::new("icacls")
        .arg(path)
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    String::from_utf8_lossy(&output.stdout)
        .replace(path.to_string_lossy().as_ref(), "")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(windows)]
#[test]
fn the_new_file_is_closed_like_the_old_one_before_it_holds_a_byte() {
    use std::rc::Rc;

    use super::super::attributes::stage_over_with;

    let (directory, path) = directory_with(Some(BEFORE));
    let account = format!(
        "{}\\{}:(F)",
        std::env::var("USERDOMAIN").unwrap(),
        std::env::var("USERNAME").unwrap()
    );
    let closed = std::process::Command::new("icacls")
        .arg(&path)
        .args(["/inheritance:r", "/grant:r", &account])
        .output()
        .unwrap();
    assert!(closed.status.success(), "{closed:?}");
    let held = rights(&path);
    let seen = Rc::new(Cell::new(false));
    let looked = Rc::clone(&seen);
    let expected = held.clone();
    let observed = move |file: &fs::File, target: &Path, bytes: &[u8]| {
        stage_over_with(
            file,
            target,
            bytes,
            &|staged| {
                assert_eq!(rights(staged), expected);
                assert_eq!(fs::metadata(staged).unwrap().len(), 0);
                assert!(fs::File::open(staged).is_err(), "another handle reads it");
                looked.set(true);
                Ok(())
            },
            &|from, to| fs::hard_link(from, to),
        )
    };

    let change = change_with_steps(
        &path,
        Steps {
            between: &|| {},
            exchange: &exchange,
            vacated: &|| {},
            stage: &observed,
        },
    )
    .unwrap();

    assert!(seen.get());
    assert_eq!(change, FileChange::Made);
    assert_eq!(fs::read(&path).unwrap(), AFTER);
    assert_eq!(rights(&path), held);
    assert_eq!(names_in(directory.path()), ["1000.jsonl"]);
}

/// A file of another account is played by an injected step: an ordinary account cannot make one.
#[cfg(unix)]
#[test]
fn a_file_whose_owner_cannot_be_given_to_its_replacement_stays_as_it_is() {
    use super::super::attributes::stage_over_with;
    use crate::tree::error::{FileChangeError, FileChangeRefusal};

    let (directory, path) = directory_with(Some(BEFORE));
    let refused = |file: &fs::File, target: &Path, bytes: &[u8]| {
        stage_over_with(file, target, bytes, &|_| Ok(()), &|_, _, _| {
            Err(io::Error::from(io::ErrorKind::PermissionDenied))
        })
    };

    let outcome = change_with(
        &path,
        Some(AFTER),
        &ResourceBounds::default(),
        &mut HeldFileWait::default(),
        Prior::Admit(&|found| found == Some(BEFORE)),
        Steps {
            between: &|| {},
            exchange: &exchange,
            vacated: &|| {},
            stage: &refused,
        },
    );

    let Err(FileChangeError::Change(error)) = outcome else {
        panic!("a refused change is required: {outcome:?}");
    };
    assert!(
        matches!(
            FileChangeRefusal::carried_by(&error),
            Some(FileChangeRefusal::RightsNotCarried { .. })
        ),
        "{error:?}"
    );
    assert_eq!(fs::read(&path).unwrap(), BEFORE);
    assert_eq!(names_in(directory.path()), ["1000.jsonl"]);
}

#[cfg(windows)]
#[test]
fn a_missing_right_is_not_waited_for() {
    use std::rc::Rc;

    /// The group every account belongs to, as `icacls` names it in any language of the system.
    const EVERY_ACCOUNT: &str = "*S-1-1-0";

    let (directory, path) = directory_with(Some(BEFORE));
    let icacls = |target: &Path, arguments: &[&str]| {
        let output = std::process::Command::new("icacls")
            .arg(target)
            .args(arguments)
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
    };
    icacls(&path, &["/deny", &format!("{EVERY_ACCOUNT}:(DE)")]);
    icacls(
        directory.path(),
        &["/deny", &format!("{EVERY_ACCOUNT}:(DC)")],
    );
    let attempts = Rc::new(Cell::new(0_u32));
    let counted = Rc::clone(&attempts);
    let staged = move |file: &fs::File, target: &Path, bytes: &[u8]| {
        counted.set(counted.get() + 1);
        stage_over(file, target, bytes)
    };

    let outcome = change_with_steps(
        &path,
        Steps {
            between: &|| {},
            exchange: &exchange,
            vacated: &|| {},
            stage: &staged,
        },
    );

    icacls(directory.path(), &["/remove:d", EVERY_ACCOUNT]);
    icacls(&path, &["/remove:d", EVERY_ACCOUNT]);
    assert!(outcome.is_err(), "{outcome:?}");
    assert_eq!(attempts.get(), 1);
    assert_eq!(fs::read(&path).unwrap(), BEFORE);
    assert_eq!(names_in(directory.path()), ["1000.jsonl"]);
}

#[cfg(windows)]
#[test]
fn a_new_file_whose_write_fails_is_not_left_beside_the_old_one() {
    use super::super::attributes::stage_over_with;

    let (directory, path) = directory_with(Some(BEFORE));
    let failing = |file: &fs::File, target: &Path, bytes: &[u8]| {
        stage_over_with(
            file,
            target,
            bytes,
            &|_| Err(io::Error::from(io::ErrorKind::StorageFull)),
            &|from, to| fs::hard_link(from, to),
        )
    };

    let outcome = change_with_steps(
        &path,
        Steps {
            between: &|| {},
            exchange: &exchange,
            vacated: &|| {},
            stage: &failing,
        },
    );

    assert!(outcome.is_err(), "{outcome:?}");
    assert_eq!(fs::read(&path).unwrap(), BEFORE);
    assert_eq!(names_in(directory.path()), ["1000.jsonl"]);
}

/// The new file of a change has the lists of the old one before it holds a byte, and keeps them.
#[cfg(target_os = "linux")]
#[test]
fn the_new_file_has_the_lists_of_the_old_one_before_it_holds_a_byte() {
    use std::os::unix::fs::PermissionsExt;
    use std::process::Command;
    use std::rc::Rc;

    use super::super::attributes::stage_over_with;

    /// The mode of a file open to its owner alone, then of one its group reads.
    const PRIVATE: u32 = 0o600;
    const GROUP_READABLE: u32 = 0o640;

    fn lists(path: &Path) -> String {
        let output = Command::new("getfacl")
            .args(["--omit-header", "--absolute-names"])
            .arg(path)
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        String::from_utf8(output.stdout).unwrap()
    }

    fn set_list(arguments: &[&str], path: &Path) {
        let status = Command::new("setfacl")
            .args(arguments)
            .arg(path)
            .status()
            .unwrap();
        assert!(status.success());
    }

    // A file with a list of its own, then a file without one in a directory that gives a default list.
    for with_list in [true, false] {
        let (directory, path) = directory_with(Some(BEFORE));
        let mode = if with_list { PRIVATE } else { GROUP_READABLE };
        fs::set_permissions(&path, fs::Permissions::from_mode(mode)).unwrap();
        if with_list {
            set_list(&["-m", "u:daemon:r"], &path);
        } else {
            set_list(&["-d", "-m", "u:daemon:rw"], directory.path());
        }
        let held = lists(&path);
        assert_eq!(held.contains("user:daemon:"), with_list, "{held}");
        let seen = Rc::new(Cell::new(false));
        let looked = Rc::clone(&seen);
        let expected = held.clone();
        let observed = move |file: &fs::File, target: &Path, bytes: &[u8]| {
            stage_over_with(
                file,
                target,
                bytes,
                &|staged| {
                    assert_eq!(lists(staged), expected, "{with_list}");
                    assert_eq!(fs::metadata(staged).unwrap().len(), 0);
                    looked.set(true);
                    Ok(())
                },
                &|_, _, _| Ok(()),
            )
        };

        let change = change_with(
            &path,
            Some(AFTER),
            &ResourceBounds::default(),
            &mut HeldFileWait::default(),
            Prior::Admit(&|found| found == Some(BEFORE)),
            Steps {
                between: &|| {},
                exchange: &exchange,
                vacated: &|| {},
                stage: &observed,
            },
        )
        .unwrap();

        assert!(seen.get());
        assert_eq!(change, FileChange::Made);
        assert_eq!(lists(&path), held, "{with_list}");
    }
}
