//! What a guarded change keeps when another program changes the file between the look and the change.

use std::cell::Cell;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use precision_resource_bounds::ResourceBounds;
use tempfile::TempDir;

use super::super::file_change::FileChange;
use super::super::replace::{Exchange, exchange};
use super::{Prior, Steps, change_with};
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
        Steps { between, exchange },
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
    use super::{Judge, Step, attempt, settle_set_aside, stage};

    let (directory, path) = directory_with(Some(BEFORE));
    let mut staged = stage(&path, AFTER).unwrap();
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
        Some(&mut staged),
        Steps {
            between: &|| {},
            exchange: &|_, _, _| Ok(false),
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
