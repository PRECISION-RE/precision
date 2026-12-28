//! A power cut on the store while a checkpoint is made leaves the ledger, the branch tip and the tree in one
//! consistent state once the project is opened again.

use precision_claims::SourceClass;
use precision_project::{CheckpointReason, Project};
use precision_store_redb::{PowerCutDisk, RedbStore, SurvivalPolicy};
use precision_version_control::VersionControl;
use precision_version_control_gix::GixVersionControl;

use crate::common::{
    Workspace, append_claim, attribution, name_claim, options, with_opening_memory,
};

type SimulatedProject = Project<RedbStore, GixVersionControl>;

fn open_on(disk: &PowerCutDisk, workspace: &Workspace) -> Box<SimulatedProject> {
    let store = RedbStore::open_with_backend(disk.backend()).unwrap();
    let opened = with_opening_memory(options(), |options, memory| {
        SimulatedProject::open_on(
            workspace.root(),
            store,
            workspace.connector(),
            options,
            memory,
            &|| Ok(()),
        )
    })
    .unwrap();
    Workspace::expect_opened(opened).0
}

#[test]
fn a_power_cut_at_any_store_operation_of_a_checkpoint_recovers_to_one_consistent_state() {
    let policies = [
        SurvivalPolicy::SyncedOnly,
        SurvivalPolicy::Everything,
        SurvivalPolicy::AlternatingUnsynced,
    ];
    let claim = name_claim(0x1000, "main", SourceClass::HumanDecision);
    let who = attribution("cli", "operator");

    // The number of operations the store performs for one checkpoint.
    let counted = Workspace::new();
    let counting_disk = PowerCutDisk::new();
    let counting = open_on(&counting_disk, &counted);
    append_claim(&counting, &claim, &who);
    let started = counting_disk.operations();
    counting
        .checkpoint(CheckpointReason::ExplicitSave)
        .unwrap()
        .into_recorded()
        .unwrap();
    let checkpoint_operations = counting_disk.operations() - started;
    assert!(checkpoint_operations > 4, "{checkpoint_operations}");

    let mut interrupted = 0;
    let mut moved = 0;
    for cut in 0..=checkpoint_operations {
        for policy in policies {
            let workspace = Workspace::new();
            let disk = PowerCutDisk::new();
            let project = open_on(&disk, &workspace);
            append_claim(&project, &claim, &who);
            disk.cut_power_at_operation(disk.operations() + cut);
            let outcome = project.checkpoint(CheckpointReason::ExplicitSave);
            let power_failed = disk.lost_power();
            drop(project);
            if power_failed {
                interrupted += 1;
                assert!(
                    outcome.is_err(),
                    "cut {cut}: an interrupted checkpoint must fail"
                );
            }

            let recovered = PowerCutDisk::from_image(disk.surviving_image(policy));
            let project = open_on(&recovered, &workspace);

            let journal = project.journal();
            assert_eq!(
                journal.pending_checkpoint().unwrap(),
                None,
                "cut {cut} {policy:?}"
            );
            let tip = project.version_control().tip().unwrap();
            if let Some(tip) = tip {
                moved += 1;
                let recorded = journal
                    .last_recorded_checkpoint()
                    .unwrap()
                    .unwrap_or_else(|| {
                        panic!("cut {cut} {policy:?}: the moved branch is recorded")
                    });
                assert_eq!(
                    recorded
                        .commit()
                        .map(precision_journal::RevisionName::as_str),
                    Some(tip.as_str())
                );
                workspace.assert_sound_and_clean();
            } else {
                assert_eq!(
                    journal.last_recorded_checkpoint().unwrap(),
                    None,
                    "cut {cut} {policy:?}"
                );
                assert_eq!(
                    journal.checkpointed_through().unwrap(),
                    precision_journal::Sequence::NONE
                );
                workspace.assert_sound();
            }
            assert_eq!(
                journal.materialized_through().unwrap(),
                journal.last_sequence().unwrap()
            );
        }
    }
    assert!(interrupted > 0, "the sweep interrupted no checkpoint");
    assert!(moved > 0, "no cut left the branch moved");
}
