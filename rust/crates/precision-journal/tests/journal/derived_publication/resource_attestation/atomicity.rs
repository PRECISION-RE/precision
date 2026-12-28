use crate::common::{Project, journal_on_power_cut_disk, status_evidence};
use precision_store_redb::{PowerCutDisk, SurvivalPolicy};

use super::{native_fixture, publish};

fn retained_publication(project: &Project) -> Vec<u8> {
    format!("{:?}", status_evidence(&project.journal)).into_bytes()
}

#[test]
fn every_storage_cut_keeps_catalog_and_producing_evidence_atomic() {
    let base = PowerCutDisk::new();
    let directory = tempfile::tempdir().unwrap();
    let project = Project {
        journal: journal_on_power_cut_disk(&base, &directory),
        directory,
    };
    let original = native_fixture(&[0xc3]);
    publish(&project, &original, &original.run).unwrap();
    let before = retained_publication(&project);
    drop(project);
    let image = base.surviving_image(SurvivalPolicy::SyncedOnly);
    let counting = PowerCutDisk::from_image(image.clone());
    let directory = tempfile::tempdir().unwrap();
    let project = Project {
        journal: journal_on_power_cut_disk(&counting, &directory),
        directory,
    };
    assert_eq!(retained_publication(&project), before);
    let replacement = native_fixture(&[0x90, 0xc3]);
    let started = counting.operations();
    publish(&project, &replacement, &replacement.run).unwrap();
    let operations = counting.operations() - started;
    let after = retained_publication(&project);
    let expected_attestation = replacement.run.attestation().unwrap();
    assert_ne!(before, after);
    assert!(operations > 0);
    eprintln!("publication storage operations: {operations}");
    drop(project);
    let mut interrupted = 0;
    let mut survived = 0;
    for cut in 0..=operations {
        for policy in [
            SurvivalPolicy::SyncedOnly,
            SurvivalPolicy::Everything,
            SurvivalPolicy::AlternatingUnsynced,
        ] {
            eprintln!("publication cut {cut}/{operations}, survival {policy:?}");
            let disk = PowerCutDisk::from_image(image.clone());
            let directory = tempfile::tempdir().unwrap();
            let project = Project {
                journal: journal_on_power_cut_disk(&disk, &directory),
                directory,
            };
            let attempt = native_fixture(&[0x90, 0xc3]);
            assert_eq!(attempt.recipe, replacement.recipe);
            assert_eq!(attempt.run.attestation().unwrap(), expected_attestation);
            disk.cut_power_at_operation(disk.operations() + cut);
            let outcome = publish(&project, &attempt, &attempt.run);
            if disk.lost_power() {
                interrupted += 1;
                assert!(outcome.is_err(), "cut {cut}: interruption must be visible");
            }
            let Project { directory, journal } = project;
            drop(journal);
            let recovered = PowerCutDisk::from_image(disk.surviving_image(policy));
            let project = Project {
                journal: journal_on_power_cut_disk(&recovered, &directory),
                directory,
            };
            let retained = retained_publication(&project);
            assert!(
                retained == before || retained == after,
                "cut {cut}, {policy:?}: catalog and evidence must be one complete state"
            );
            if retained == after {
                survived += 1;
            } else {
                assert!(
                    !(outcome.is_ok() && policy == SurvivalPolicy::SyncedOnly),
                    "cut {cut}: successful publication must be durable"
                );
            }
        }
    }
    assert!(interrupted > 0);
    assert!(survived > 0);
}
