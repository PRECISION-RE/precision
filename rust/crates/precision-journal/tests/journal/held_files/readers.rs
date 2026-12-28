//! Commands given while another program reads the files of the tree that they replace.

use std::fs;
use std::thread;

use precision_claims::SourceClass;
use precision_journal::{AppendOutcome, AppendRequest, ManifestEdit, Sequence};
use precision_project_format::constants::PROJECT_DIRECTORY;
use precision_project_format::{EntityFile, ProjectFile};

use super::constants::{HOLD_INSTANT, SHARE_READ, SHARE_READ_WRITE_DELETE};
use super::hold::reader;
use crate::common::{
    Project, assert_edit, assert_request, element, input, manifest_bytes, manifest_request,
    name_claim, person,
};

#[test]
fn a_command_reaches_the_tree_while_a_scanner_holds_the_files_it_replaces() {
    let project = Project::new();
    let first = name_claim(0x1000, "first", SourceClass::DebugInformation);
    let second = name_claim(0x1000, "second", SourceClass::HumanDecision);
    project
        .journal
        .append(&assert_request(std::slice::from_ref(&first)))
        .unwrap()
        .continue_value()
        .expect("append completed");
    let entity = reader(&project.file_of(0x1000), SHARE_READ_WRITE_DELETE);
    let manifest = reader(
        &project.root().join(ProjectFile::manifest_path()),
        SHARE_READ_WRITE_DELETE,
    );

    let outcome = project
        .journal
        .append(
            &AppendRequest::builder()
                .attribution(person())
                .edits(vec![assert_edit(&second)])
                .manifest_edits(vec![ManifestEdit::add_input(input())])
                .build(),
        )
        .unwrap()
        .continue_value()
        .expect("append completed");

    assert_eq!(
        outcome,
        AppendOutcome::Committed {
            sequence: Sequence::new(2)
        }
    );
    let written = EntityFile::parse(
        element(0x1000),
        &fs::read(project.file_of(0x1000)).unwrap(),
        project.journal.bounds(),
    )
    .unwrap();
    assert_eq!(written.claims().len(), 2);
    assert_eq!(
        manifest_bytes(&project).unwrap(),
        project.journal.manifest().unwrap().to_bytes().unwrap()
    );
    drop((entity, manifest));
}

#[test]
fn a_command_waits_for_a_reader_that_lets_go_of_a_file() {
    let project = Project::new();
    let held = reader(
        &project.root().join(ProjectFile::manifest_path()),
        SHARE_READ,
    );

    let outcome = thread::scope(|scope| {
        scope.spawn(move || {
            thread::sleep(HOLD_INSTANT);
            drop(held);
        });
        project.journal.append(&manifest_request(
            person(),
            vec![ManifestEdit::add_input(input())],
        ))
    })
    .unwrap()
    .continue_value()
    .expect("append completed");

    assert_eq!(
        outcome,
        AppendOutcome::Committed {
            sequence: Sequence::new(1)
        }
    );
    assert_eq!(
        manifest_bytes(&project).unwrap(),
        project.journal.manifest().unwrap().to_bytes().unwrap()
    );
}

#[test]
fn a_held_leftover_does_not_keep_the_project_from_opening() {
    let project = Project::new();
    let leftover = project
        .root()
        .join(PROJECT_DIRECTORY)
        .join(".precision-held.tmp");
    fs::write(&leftover, b"partial write").unwrap();
    let held = reader(&leftover, SHARE_READ);

    let report = project
        .recover()
        .unwrap()
        .continue_value()
        .expect("recovery completed");

    assert_eq!(report.leftovers_removed(), 0);
    assert!(leftover.exists());
    drop(held);
}
