//! Recovery after a crash at the named cut points of a transaction, and after a power cut on the store.

use std::fs;
use std::sync::Arc;

use precision_claims::SourceClass;
use precision_cut_points::CutAt;
use precision_journal::constants::{
    JOURNAL_COMMITTED_BEFORE_MATERIALIZATION, MATERIALIZATION_PARTIAL,
};
use precision_journal::{JournalError, RecoveryConflict, Sequence};
use precision_project_format::EntityFile;
use precision_store_redb::{PowerCutDisk, SurvivalPolicy};

use crate::common::{
    Project, assert_request, element, journal_on_power_cut_disk, name_claim, person, revision,
};

fn crashing_at(point: precision_cut_points::CutPoint) -> (Project, Arc<CutAt>) {
    let hook = Arc::new(CutAt::new(point));
    let mut project = Project::new();
    project.journal = project.journal.with_cut_hook(hook.clone());
    (project, hook)
}

fn recover<S: precision_store::Store>(
    journal: &precision_journal::Journal<S>,
    base: Option<&precision_journal::RevisionName>,
) -> Result<std::ops::ControlFlow<(), precision_journal::RecoveryReport>, JournalError> {
    let bounds = *journal.bounds();
    let memory = precision_resource_bounds::ScopedMemory::new(&bounds);
    journal.recover(base, &memory, &|| Ok(()))
}

fn three_claims() -> Vec<precision_claims::Claim> {
    vec![
        name_claim(0x1000, "a", SourceClass::HumanDecision),
        name_claim(0x2000, "b", SourceClass::HumanDecision),
        name_claim(0x3000, "c", SourceClass::HumanDecision),
    ]
}

#[test]
fn checkpoint_typed_stop_preserves_recovery_leftovers_and_watermark() {
    let project = Project::new();
    let leftover = project
        .directory
        .path()
        .join(precision_project_format::constants::PROJECT_DIRECTORY)
        .join(".precision-recovery-test.tmp");
    fs::write(&leftover, b"pending").unwrap();
    let before = project.journal.materialized_through().unwrap();
    let bounds = precision_resource_bounds::ResourceBounds::default();
    let memory = precision_resource_bounds::ScopedMemory::new(&bounds);
    let outcome = precision_wire_model::with_typed_failure_scope(|capture| {
        let recovered = project.journal.recover(None, &memory, &|| {
            assert_eq!(capture.capture(), Ok(true));
            Ok(())
        });
        assert!(matches!(recovered, Ok(std::ops::ControlFlow::Break(()))));
        Err::<(), _>(std::io::Error::from(std::io::ErrorKind::Interrupted))
    });
    assert!(
        matches!(outcome, Err(precision_wire_model::TypedFailureBoundaryError::Operation(source))
        if source.kind() == std::io::ErrorKind::Interrupted)
    );
    assert_eq!(fs::read(&leftover).unwrap(), b"pending");
    assert_eq!(project.journal.materialized_through().unwrap(), before);
}

#[test]
fn checkpoint_typed_stop_before_replay_preserves_tree_and_watermark() {
    let (project, _) = crashing_at(JOURNAL_COMMITTED_BEFORE_MATERIALIZATION);
    assert!(
        project
            .journal
            .append(&assert_request(&three_claims()))
            .is_err()
    );
    let project = project.reopened();
    let before = project.journal.materialized_through().unwrap();
    let calls = std::cell::Cell::new(0);
    let bounds = precision_resource_bounds::ResourceBounds::default();
    let memory = precision_resource_bounds::ScopedMemory::new(&bounds);
    let outcome = precision_wire_model::with_typed_failure_scope(|capture| {
        let recovered = project.journal.recover(None, &memory, &|| {
            calls.set(calls.get() + 1);
            if calls.get() == 2 {
                assert_eq!(capture.capture(), Ok(true));
            }
            Ok(())
        });
        assert!(matches!(recovered, Ok(std::ops::ControlFlow::Break(()))));
        Err::<(), _>(std::io::Error::from(std::io::ErrorKind::Interrupted))
    });
    assert!(
        matches!(outcome, Err(precision_wire_model::TypedFailureBoundaryError::Operation(source))
        if source.kind() == std::io::ErrorKind::Interrupted)
    );
    assert_eq!(project.journal.materialized_through().unwrap(), before);
    for address in [0x1000, 0x2000, 0x3000] {
        assert!(project.read_file(address).is_none());
    }
}

#[test]
fn a_crash_after_the_commit_and_before_the_tree_is_repaired_by_replaying_the_entry() {
    let (project, hook) = crashing_at(JOURNAL_COMMITTED_BEFORE_MATERIALIZATION);

    let error = project
        .journal
        .append(&assert_request(&three_claims()))
        .unwrap_err();

    assert!(matches!(error, JournalError::Cut(_)));
    assert_eq!(hook.hits(), 1);
    for address in [0x1000, 0x2000, 0x3000] {
        assert!(
            project.read_file(address).is_none(),
            "the tree is untouched"
        );
    }

    let project = project.reopened();
    assert_eq!(
        project.journal.materialized_through().unwrap(),
        Sequence::NONE
    );
    let report = recover(&project.journal, None)
        .unwrap()
        .continue_value()
        .expect("recovery completed");

    assert_eq!(report.replayed(), [Sequence::new(1)]);
    assert_eq!(
        project.journal.materialized_through().unwrap(),
        Sequence::new(1)
    );
    for address in [0x1000, 0x2000, 0x3000] {
        let indexed = project.journal.entity(element(address)).unwrap();
        assert_eq!(
            project.read_file(address).unwrap(),
            indexed.to_bytes().unwrap()
        );
    }
}

#[test]
fn a_crash_in_the_middle_of_the_materialization_is_completed_by_recovery() {
    let (project, _hook) = crashing_at(MATERIALIZATION_PARTIAL);

    let error = project
        .journal
        .append(&assert_request(&three_claims()))
        .unwrap_err();

    assert!(matches!(error, JournalError::Cut(_)));
    let written = [0x1000, 0x2000, 0x3000]
        .into_iter()
        .filter(|address| project.read_file(*address).is_some())
        .count();
    assert_eq!(written, 1, "the first file is written, the others are not");

    let project = project.reopened();
    let report = recover(&project.journal, None)
        .unwrap()
        .continue_value()
        .expect("recovery completed");

    assert_eq!(report.replayed(), [Sequence::new(1)]);
    for address in [0x1000, 0x2000, 0x3000] {
        let indexed = project.journal.entity(element(address)).unwrap();
        assert_eq!(
            project.read_file(address).unwrap(),
            indexed.to_bytes().unwrap()
        );
    }
}

#[test]
fn recovering_twice_replays_nothing_the_second_time() {
    let (project, _hook) = crashing_at(JOURNAL_COMMITTED_BEFORE_MATERIALIZATION);
    project
        .journal
        .append(&assert_request(&three_claims()))
        .unwrap_err();
    let project = project.reopened();
    recover(&project.journal, None)
        .unwrap()
        .continue_value()
        .expect("recovery completed");

    let second = recover(&project.journal, None)
        .unwrap()
        .continue_value()
        .expect("recovery completed");

    assert_eq!(second.replayed(), []);
}

#[test]
fn recovery_resumes_after_entries_that_were_materialized() {
    let project = Project::new();
    project
        .journal
        .append(&assert_request(&[name_claim(
            0x1000,
            "first",
            SourceClass::HumanDecision,
        )]))
        .unwrap()
        .continue_value()
        .expect("append completed");
    let hook = Arc::new(CutAt::new(JOURNAL_COMMITTED_BEFORE_MATERIALIZATION));
    let mut project = project;
    project.journal = project.journal.with_cut_hook(hook);
    project
        .journal
        .append(&assert_request(&[name_claim(
            0x2000,
            "second",
            SourceClass::HumanDecision,
        )]))
        .unwrap_err();

    let project = project.reopened();
    let report = recover(&project.journal, None)
        .unwrap()
        .continue_value()
        .expect("recovery completed");

    assert_eq!(report.replayed(), [Sequence::new(2)]);
}

#[test]
fn leftover_temporary_files_are_cleared_by_recovery() {
    let project = Project::new();
    project
        .journal
        .append(&assert_request(&[name_claim(
            0x1000,
            "a",
            SourceClass::HumanDecision,
        )]))
        .unwrap()
        .continue_value()
        .expect("append completed");
    let leftover = project
        .file_of(0x1000)
        .with_file_name(".precision-crash.tmp");
    fs::write(&leftover, "partial write").unwrap();

    let report = recover(&project.journal, None)
        .unwrap()
        .continue_value()
        .expect("recovery completed");

    assert_eq!(report.leftovers_removed(), 1);
    assert!(!leftover.exists());
    assert!(project.read_file(0x1000).is_some());
}

#[test]
fn a_file_changed_behind_a_pending_entry_is_a_conflict_that_overwrites_nothing() {
    let (project, _hook) = crashing_at(JOURNAL_COMMITTED_BEFORE_MATERIALIZATION);
    project
        .journal
        .append(&assert_request(&[name_claim(
            0x1000,
            "pending",
            SourceClass::HumanDecision,
        )]))
        .unwrap_err();
    let outside = EntityFile::builder()
        .element(element(0x1000))
        .claims([name_claim(
            0x1000,
            "someone else",
            SourceClass::DebugInformation,
        )])
        .build()
        .unwrap();
    let path = project.file_of(0x1000);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, outside.to_bytes().unwrap()).unwrap();

    let project = project.reopened();
    let error = recover(&project.journal, None).unwrap_err();

    let JournalError::Recovery(conflict) = error else {
        panic!("a recovery conflict expected");
    };
    assert!(matches!(
        *conflict,
        RecoveryConflict::FileDiverged { sequence, .. } if sequence == Sequence::new(1)
    ));
    assert_eq!(fs::read(&path).unwrap(), outside.to_bytes().unwrap());
    assert_eq!(
        project.journal.materialized_through().unwrap(),
        Sequence::NONE
    );
}

#[test]
fn a_pending_entry_made_on_another_revision_is_a_conflict() {
    let (project, _hook) = crashing_at(JOURNAL_COMMITTED_BEFORE_MATERIALIZATION);
    let claim = name_claim(0x1000, "pending", SourceClass::HumanDecision);
    let request = precision_journal::AppendRequest::builder()
        .base(revision("branch-a"))
        .attribution(person())
        .edits(vec![crate::common::assert_edit(&claim)])
        .build();
    project.journal.append(&request).unwrap_err();
    let project = project.reopened();

    let error = recover(&project.journal, Some(&revision("branch-b"))).unwrap_err();

    let JournalError::Recovery(conflict) = error else {
        panic!("a recovery conflict expected");
    };
    assert!(matches!(
        *conflict.into_inner(),
        RecoveryConflict::BaseMoved { recorded, current, .. }
            if recorded == Some(revision("branch-a")) && current == Some(revision("branch-b"))
    ));
    assert!(project.read_file(0x1000).is_none());
    let report = recover(&project.journal, Some(&revision("branch-a")))
        .unwrap()
        .continue_value()
        .expect("recovery completed");
    assert_eq!(report.replayed(), [Sequence::new(1)]);
}

#[test]
fn checkpoints_cannot_be_planned_over_an_entry_that_is_not_in_the_tree() {
    let (project, _hook) = crashing_at(JOURNAL_COMMITTED_BEFORE_MATERIALIZATION);
    project
        .journal
        .append(&assert_request(&three_claims()))
        .unwrap_err();
    let project = project.reopened();

    assert!(matches!(
        project.journal.plan_checkpoint(),
        Err(JournalError::NotMaterialized { sequence }) if sequence == Sequence::new(1)
    ));
    recover(&project.journal, None)
        .unwrap()
        .continue_value()
        .expect("recovery completed");
    assert!(project.journal.plan_checkpoint().unwrap().is_some());
}

#[test]
fn a_power_cut_during_the_commit_leaves_the_journal_the_index_and_the_tree_in_one_state() {
    let policies = [
        SurvivalPolicy::SyncedOnly,
        SurvivalPolicy::Everything,
        SurvivalPolicy::AlternatingUnsynced,
    ];
    let claims = three_claims();

    // The image of a store that already holds the schema record and nothing else.
    let base = PowerCutDisk::new();
    let seeded = tempfile::tempdir().unwrap();
    drop(journal_on_power_cut_disk(&base, &seeded));
    let image = base.surviving_image(SurvivalPolicy::SyncedOnly);

    let counting = PowerCutDisk::from_image(image.clone());
    let directory = tempfile::tempdir().unwrap();
    let journal = journal_on_power_cut_disk(&counting, &directory);
    let started = counting.operations();
    journal
        .append(&assert_request(&claims))
        .unwrap()
        .continue_value()
        .expect("append completed");
    let commit_operations = counting.operations() - started;
    assert!(commit_operations > 2);

    let mut interrupted = 0;
    let mut survived = 0;
    for cut in 0..=commit_operations {
        for policy in policies {
            let directory = tempfile::tempdir().unwrap();
            let disk = PowerCutDisk::from_image(image.clone());
            let journal = journal_on_power_cut_disk(&disk, &directory);
            disk.cut_power_at_operation(disk.operations() + cut);
            let outcome = journal.append(&assert_request(&claims));
            let power_failed_during_append = disk.lost_power();
            drop(journal);
            if power_failed_during_append {
                interrupted += 1;
                assert!(
                    outcome.is_err(),
                    "cut {cut}: an interrupted append must fail"
                );
            } else {
                assert!(
                    matches!(outcome, Ok(std::ops::ControlFlow::Continue(_))),
                    "cut {cut}: the completed append must not stop"
                );
            }

            let recovered = PowerCutDisk::from_image(disk.surviving_image(policy));
            let journal = journal_on_power_cut_disk(&recovered, &directory);
            recover(&journal, None)
                .unwrap()
                .continue_value()
                .expect("recovery completed");

            let entry = journal.entry(Sequence::new(1)).unwrap();
            if entry.is_some() {
                survived += 1;
                assert_eq!(journal.last_sequence().unwrap(), Sequence::new(1));
                assert_eq!(journal.materialized_through().unwrap(), Sequence::new(1));
                for claim in &claims {
                    let indexed = journal.entity(claim.content().element()).unwrap();
                    let path =
                        crate::common::path_of_element(&directory, claim.content().element());
                    assert_eq!(fs::read(path).unwrap(), indexed.to_bytes().unwrap());
                }
            } else {
                assert_eq!(journal.last_sequence().unwrap(), Sequence::NONE);
                assert_eq!(
                    journal.entities().unwrap(),
                    Vec::<precision_project_format::EntityFile>::new()
                );
                assert!(!directory.path().join("precision").exists());
                assert!(
                    !(outcome.is_ok() && policy == SurvivalPolicy::SyncedOnly),
                    "cut {cut}: a returned append must be durable"
                );
            }
        }
    }
    assert!(interrupted > 0, "the sweep interrupted no commit");
    assert!(survived > 0, "no cut left the entry durable");
}

#[test]
fn after_a_failed_commit_the_journal_refuses_writes_until_the_project_is_reopened() {
    let directory = tempfile::tempdir().unwrap();
    let disk = PowerCutDisk::new();
    let journal = journal_on_power_cut_disk(&disk, &directory);
    disk.cut_power_at_operation(disk.operations());

    let error = journal
        .append(&assert_request(&[name_claim(
            0x1000,
            "a",
            SourceClass::HumanDecision,
        )]))
        .unwrap_err();
    assert!(matches!(
        error,
        JournalError::CommitUncertain { sequence: Some(sequence), .. } if sequence == Sequence::new(1)
    ));

    let again = journal
        .append(&assert_request(&[name_claim(
            0x2000,
            "b",
            SourceClass::HumanDecision,
        )]))
        .unwrap_err();
    assert!(matches!(
        again,
        JournalError::Store(precision_store::StoreError::ReopenRequired)
    ));
}
