//! A process that stops while a change holds a file aside loses no version, and the next one settles it.

use std::error::Error;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use precision_claims::SourceClass;
use precision_cut_points::{CutAt, CutHook, CutInterrupt, CutPoint};
use precision_journal::constants::JOURNAL_COMMITTED_BEFORE_MATERIALIZATION;
use precision_journal::{DivergenceChoice, JournalError, RecoveryConflict, Sequence};
use precision_project_format::EntityFile;
use precision_resource_bounds::ResourceBounds;
use precision_store_redb::PowerCutDisk;

use crate::common::{
    Project, assert_request, element, journal_on_power_cut_disk, name_claim, path_in, record,
    revision,
};

/// Address of the entity the tests change.
const ADDRESS: u64 = 0x1000;

/// Content another program wrote under the name, then under another one.
const OUTSIDE_BYTES: &[u8] = b"a version written by another program\n";
const THIRD_BYTES: &[u8] = b"a version written by a second program\n";

/// The name of the file of `path` set aside or kept, with `suffix`.
fn beside(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(suffix);
    PathBuf::from(name)
}

/// A project whose entry 2 is recorded and was not written: the process stopped before the tree changed.
fn stopped_project() -> Project {
    let mut project = Project::new();
    project
        .journal
        .append(&assert_request(&[name_claim(
            ADDRESS,
            "first",
            SourceClass::HumanDecision,
        )]))
        .unwrap()
        .continue_value()
        .expect("append completed");
    project.journal = project.journal.with_cut_hook(Arc::new(CutAt::new(
        JOURNAL_COMMITTED_BEFORE_MATERIALIZATION,
    )));
    project
        .journal
        .append(&assert_request(&[name_claim(
            ADDRESS,
            "second",
            SourceClass::HumanDecision,
        )]))
        .unwrap_err();
    project.reopened()
}

#[test]
fn a_file_a_stopped_change_set_aside_is_back_before_its_entry_is_written() {
    let project = stopped_project();
    let path = project.file_of(ADDRESS);
    fs::rename(&path, beside(&path, ".precision-aside")).unwrap();

    let report = project
        .recover()
        .unwrap()
        .continue_value()
        .expect("recovery completed");

    assert_eq!(report.replayed(), [Sequence::new(2)]);
    let written = EntityFile::parse(
        element(ADDRESS),
        &fs::read(&path).unwrap(),
        project.journal.bounds(),
    )
    .unwrap();
    assert_eq!(written.claims().len(), 2);
    assert!(!beside(&path, ".precision-aside").exists());
}

#[test]
fn a_version_set_aside_takes_its_name_back_and_the_entry_stays_pending() {
    let project = stopped_project();
    let path = project.file_of(ADDRESS);
    fs::write(beside(&path, ".precision-aside"), OUTSIDE_BYTES).unwrap();
    fs::remove_file(&path).unwrap();

    let error = project.recover().unwrap_err();

    let JournalError::Recovery(conflict) = error else {
        panic!("a recovery conflict expected");
    };
    assert!(matches!(
        *conflict.into_inner(),
        RecoveryConflict::FileDiverged { .. }
    ));
    assert_eq!(fs::read(&path).unwrap(), OUTSIDE_BYTES);
    assert_eq!(
        project.journal.materialized_through().unwrap(),
        Sequence::new(1)
    );
}

#[test]
fn an_exchange_backup_is_reviewed_before_it_replaces_the_recorded_bytes() {
    for choice in [DivergenceChoice::KeepTree, DivergenceChoice::KeepRecorded] {
        let project = stopped_project();
        let path = project.file_of(ADDRESS);
        let aside = beside(&path, ".precision-exchanged");
        let entry = project.journal.entry(Sequence::new(2)).unwrap().unwrap();
        let after = entry.changes()[0].after_file().unwrap().to_bytes().unwrap();
        fs::write(&path, &after).unwrap();
        fs::write(&aside, OUTSIDE_BYTES).unwrap();
        let inspect = || project.journal.pending_divergence(None).unwrap().unwrap();
        let review = inspect();
        assert_eq!(review.files()[0].tree(), Some(OUTSIDE_BYTES));
        assert_eq!(review.files()[0].recorded(), Some(after.as_slice()));
        assert_eq!(fs::read(&path).unwrap(), after);
        assert_eq!(fs::read(&aside).unwrap(), OUTSIDE_BYTES);

        let user = record("cli", "operator", None);
        fs::write(&aside, THIRD_BYTES).unwrap();
        let stale = project
            .journal
            .resolve_divergence(review.identity(), choice, None, &user);
        assert!(matches!(stale, Err(JournalError::DivergenceChanged)));
        assert_eq!(fs::read(&path).unwrap(), after);
        assert_eq!(fs::read(&aside).unwrap(), THIRD_BYTES);

        let kept = project
            .journal
            .resolve_divergence(inspect().identity(), choice, None, &user)
            .unwrap();
        assert!(!aside.exists());
        assert_eq!(
            project.journal.materialized_through().unwrap(),
            Sequence::new(2)
        );
        match choice {
            DivergenceChoice::KeepTree => {
                assert_eq!(kept, [] as [std::path::PathBuf; 0]);
                assert_eq!(fs::read(path).unwrap(), THIRD_BYTES);
            }
            DivergenceChoice::KeepRecorded => {
                assert_eq!(kept.len(), 1);
                assert_eq!(fs::read(&kept[0]).unwrap(), THIRD_BYTES);
                assert_eq!(fs::read(path).unwrap(), after);
            }
        }
    }
}

#[test]
fn inspecting_an_empty_reservation_does_not_remove_it() {
    let project = stopped_project();
    let path = project.file_of(ADDRESS);
    let spare = beside(&path, ".precision-exchanged");
    fs::create_dir(&spare).unwrap();
    assert!(project.journal.pending_divergence(None).unwrap().is_none());
    assert!(spare.is_dir());
}

#[test]
fn a_version_set_aside_beside_another_one_under_its_name_is_kept_and_named() {
    let project = stopped_project();
    let path = project.file_of(ADDRESS);
    fs::write(beside(&path, ".precision-aside"), OUTSIDE_BYTES).unwrap();
    fs::write(&path, THIRD_BYTES).unwrap();

    let error = project.recover().unwrap_err();

    let JournalError::Recovery(conflict) = error else {
        panic!("a recovery conflict expected");
    };
    let RecoveryConflict::VersionKept { kept, .. } = *conflict.into_inner() else {
        panic!("a kept version expected");
    };
    assert_eq!(kept, beside(&path, ".precision-kept"));
    assert_eq!(fs::read(kept).unwrap(), OUTSIDE_BYTES);
    assert_eq!(fs::read(&path).unwrap(), THIRD_BYTES);
}

#[test]
fn the_decision_requires_a_person_and_the_exact_versions_that_person_reviewed() {
    let project = stopped_project();
    let path = project.file_of(ADDRESS);
    fs::write(&path, OUTSIDE_BYTES).unwrap();
    let journal = &project.journal;
    let review = journal.pending_divergence(None).unwrap().unwrap();
    assert_eq!(review.files().len(), 1);
    assert_eq!(review.files()[0].tree(), Some(OUTSIDE_BYTES));
    assert_ne!(review.files()[0].recorded(), Some(OUTSIDE_BYTES));
    let choice = DivergenceChoice::KeepRecorded;
    let agent = record("mcp", "agent", Some("test-model"));
    let user = record("cli", "operator", None);

    let refusal = journal
        .resolve_divergence(review.identity(), choice, None, &agent)
        .unwrap_err();
    assert!(matches!(
        refusal,
        JournalError::DivergenceChoiceRequiresHuman
    ));
    assert_eq!(fs::read(&path).unwrap(), OUTSIDE_BYTES);

    fs::write(&path, THIRD_BYTES).unwrap();
    let refusal = journal
        .resolve_divergence(review.identity(), choice, None, &user)
        .unwrap_err();
    assert!(matches!(refusal, JournalError::DivergenceChanged));
    assert_eq!(fs::read(&path).unwrap(), THIRD_BYTES);
    assert_eq!(journal.materialized_through().unwrap(), Sequence::new(1));
    assert!(!beside(&path, ".precision-kept").exists());
}

#[test]
fn either_decision_survives_reopening_and_keeps_both_versions() {
    for choice in [DivergenceChoice::KeepTree, DivergenceChoice::KeepRecorded] {
        let project = stopped_project();
        let path = project.file_of(ADDRESS);
        fs::write(&path, OUTSIDE_BYTES).unwrap();
        let review = project.journal.pending_divergence(None).unwrap().unwrap();
        let recorded = review.files()[0].recorded().unwrap();
        let user = record("cli", "operator", None);

        let kept = project
            .journal
            .resolve_divergence(review.identity(), choice, None, &user)
            .unwrap();

        let project = project.reopened();
        let report = project.recover().unwrap().continue_value().unwrap();
        assert_eq!(report.replayed(), [] as [Sequence; 0]);
        assert_eq!(
            project.journal.materialized_through().unwrap(),
            Sequence::new(2)
        );
        assert!(project.journal.pending_divergence(None).unwrap().is_none());
        match choice {
            DivergenceChoice::KeepTree => {
                assert_eq!(kept, [] as [std::path::PathBuf; 0]);
                assert_eq!(fs::read(&path).unwrap(), OUTSIDE_BYTES);
                let entry = project.journal.entry(review.sequence()).unwrap().unwrap();
                assert_eq!(
                    entry.changes()[0].after_file().unwrap().to_bytes().unwrap(),
                    recorded
                );
            }
            DivergenceChoice::KeepRecorded => {
                assert_eq!(fs::read(&path).unwrap(), recorded);
                assert_eq!(kept, [beside(&path, ".precision-kept")]);
                assert_eq!(fs::read(&kept[0]).unwrap(), OUTSIDE_BYTES);
            }
        }
    }
}

#[test]
fn a_change_of_revision_requires_review_of_the_files_on_the_new_revision() {
    let project = stopped_project();
    let path = project.file_of(ADDRESS);
    let unchanged = fs::read(&path).unwrap();
    let first = revision("first");
    let second = revision("second");
    let review = project
        .journal
        .pending_divergence(Some(&first))
        .unwrap()
        .unwrap();
    assert!(review.base_moved());
    assert_eq!(review.files()[0].tree(), Some(unchanged.as_slice()));
    let user = record("cli", "operator", None);
    let choice = DivergenceChoice::KeepTree;

    let refusal = project
        .journal
        .resolve_divergence(review.identity(), choice, Some(&second), &user)
        .unwrap_err();

    assert!(matches!(refusal, JournalError::DivergenceChanged));
    assert_eq!(fs::read(&path).unwrap(), unchanged);
    assert_eq!(
        project.journal.materialized_through().unwrap(),
        Sequence::new(1)
    );
}

#[test]
fn inspection_leaves_the_tree_and_a_displaced_file_unchanged() {
    let project = stopped_project();
    let path = project.file_of(ADDRESS);
    let aside = beside(&path, ".precision-aside");
    fs::write(&path, OUTSIDE_BYTES).unwrap();
    fs::write(&aside, THIRD_BYTES).unwrap();

    let review = project.journal.pending_divergence(None).unwrap().unwrap();

    assert_eq!(review.files()[0].tree(), Some(OUTSIDE_BYTES));
    assert_eq!(fs::read(&path).unwrap(), OUTSIDE_BYTES);
    assert_eq!(fs::read(&aside).unwrap(), THIRD_BYTES);
    assert!(!beside(&path, ".precision-kept").exists());
    assert_eq!(
        project.journal.materialized_through().unwrap(),
        Sequence::new(1)
    );
}

/// The message of `error` and of each of its causes.
fn chain(error: &dyn Error) -> String {
    std::iter::successors(Some(error), |&cause| cause.source())
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join(": ")
}

#[test]
fn a_removed_file_is_told_as_removed_and_not_as_kept() {
    let project = stopped_project();
    fs::remove_file(project.file_of(ADDRESS)).unwrap();

    let message = chain(&project.recover().unwrap_err());

    assert!(message.contains("was removed"), "{message}");
    assert!(!message.contains("is kept"), "{message}");
}

#[test]
fn a_version_kept_beside_a_vacant_name_is_not_said_to_have_the_name() {
    let project = stopped_project();
    let path = project.file_of(ADDRESS);
    fs::write(beside(&path, ".precision-exchanged"), OUTSIDE_BYTES).unwrap();
    fs::remove_file(&path).unwrap();

    let message = chain(&project.recover().unwrap_err());

    assert!(!path.exists());
    assert!(message.contains(".precision-kept"), "{message}");
    assert!(!message.contains("has the name"), "{message}");
}

#[cfg(windows)]
#[test]
fn a_choice_that_stops_at_a_later_file_still_names_the_versions_it_kept() {
    use std::os::windows::fs::OpenOptionsExt;

    const SECOND: u64 = 0x2000;
    /// Sharing of a handle that lets others read, and neither write nor delete.
    const SHARE_READ: u32 = 0x0001;

    let mut project = Project::new();
    project.journal = project.journal.with_cut_hook(Arc::new(CutAt::new(
        JOURNAL_COMMITTED_BEFORE_MATERIALIZATION,
    )));
    project
        .journal
        .append(&assert_request(&[
            name_claim(ADDRESS, "first", SourceClass::HumanDecision),
            name_claim(SECOND, "second", SourceClass::HumanDecision),
        ]))
        .unwrap_err();
    let project = project.reopened();
    let (first, second) = (project.file_of(ADDRESS), project.file_of(SECOND));
    for path in [&first, &second] {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, OUTSIDE_BYTES).unwrap();
    }
    let review = project.journal.pending_divergence(None).unwrap().unwrap();
    let held = fs::OpenOptions::new()
        .read(true)
        .share_mode(SHARE_READ)
        .open(&second)
        .unwrap();

    let error = project
        .journal
        .resolve_divergence(
            review.identity(),
            DivergenceChoice::KeepRecorded,
            None,
            &record("cli", "operator", None),
        )
        .unwrap_err();

    drop(held);
    let kept = beside(&first, ".precision-kept");
    assert_eq!(fs::read(&kept).unwrap(), OUTSIDE_BYTES);
    let message = chain(&error);
    let name = kept.file_name().unwrap().to_str().unwrap();
    assert!(message.contains(name), "{message}");
}

#[test]
fn a_file_above_the_bound_names_the_ways_out() {
    let project = stopped_project();
    let path = project.file_of(ADDRESS);
    let size = fs::metadata(&path).unwrap().len();
    let limit = size + 1024;
    fs::write(&path, vec![b' '; usize::try_from(limit).unwrap() + 1]).unwrap();
    let project = project.reopened_with_bounds(
        ResourceBounds::builder()
            .project_file_size_bytes(limit)
            .build(),
    );

    let inspected = chain(&project.journal.pending_divergence(None).unwrap_err());
    let replayed = chain(&project.recover().unwrap_err());

    for message in [inspected, replayed] {
        for part in ["move it", "project-file-size"] {
            assert!(message.contains(part), "{part}: {message}");
        }
    }
}

/// Cuts the power of the store once the entry is committed, and lets the command go on.
#[derive(Debug)]
struct PowerCutAfterCommit(PowerCutDisk);

impl CutHook for PowerCutAfterCommit {
    fn reached(&self, point: CutPoint) -> Result<(), CutInterrupt> {
        if point == JOURNAL_COMMITTED_BEFORE_MATERIALIZATION {
            self.0.cut_power_at_operation(self.0.operations());
        }
        Ok(())
    }
}

#[test]
fn a_written_entry_the_store_does_not_confirm_is_told_as_recorded() {
    let disk = PowerCutDisk::new();
    let directory = tempfile::tempdir().unwrap();
    let journal = journal_on_power_cut_disk(&disk, &directory)
        .with_cut_hook(Arc::new(PowerCutAfterCommit(disk.clone())));

    let error = journal
        .append(&assert_request(&[name_claim(
            ADDRESS,
            "first",
            SourceClass::HumanDecision,
        )]))
        .unwrap_err();

    assert!(path_in(&directory, ADDRESS).exists());
    assert!(error.requires_store_reopen(), "{error:?}");
    let message = chain(&error);
    for part in ["recorded as entry 1", "do not give it again"] {
        assert!(message.contains(part), "{part}: {message}");
    }
}
