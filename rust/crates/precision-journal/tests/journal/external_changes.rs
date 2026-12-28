//! Changes made to the tree while the project was not open, such as a `git checkout`, imported as one entry.

use std::fs;

use precision_attribution::TrackingLevel;
use precision_claims::SourceClass;
use precision_journal::{AppendOutcome, OperationKind, Sequence};
use precision_project_format::{
    EntityFile, ProjectFile, ProjectManifest, TreeImport, TreeReader, replace_file,
};
use precision_resource_bounds::ResourceBounds;

use crate::common::{Project, assert_request, attribution, element, name_claim, person, revision};

fn external() -> precision_attribution::TrackedAttribution {
    attribution(TrackingLevel::Complete, "vcs-external", "vcs-external")
}

fn read_tree(project: &Project) -> TreeImport {
    replace_file(
        &project.root().join(ProjectFile::manifest_path()),
        &ProjectManifest::builder().build().to_bytes().unwrap(),
    )
    .unwrap();
    TreeReader::new(&ResourceBounds::default())
        .read(&project.root())
        .unwrap()
}

fn import(project: &Project) -> AppendOutcome {
    let tree = read_tree(project);
    project
        .journal
        .import_external(&tree, None, external())
        .unwrap()
        .continue_value()
        .expect("import completed")
}

#[test]
fn a_tree_in_line_with_the_journal_imports_nothing() {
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

    assert_eq!(import(&project), AppendOutcome::Unchanged);
    assert_eq!(project.journal.last_sequence().unwrap(), Sequence::new(1));
}

#[test]
fn a_file_changed_outside_the_project_is_imported_as_one_attributed_entry() {
    let project = Project::new();
    let original = name_claim(0x1000, "original", SourceClass::HumanDecision);
    project
        .journal
        .append(&assert_request(std::slice::from_ref(&original)))
        .unwrap()
        .continue_value()
        .expect("append completed");
    let replaced = name_claim(0x1000, "replaced", SourceClass::DebugInformation);
    let outside = EntityFile::builder()
        .element(element(0x1000))
        .claims([replaced.clone()])
        .build()
        .unwrap();
    fs::write(project.file_of(0x1000), outside.to_bytes().unwrap()).unwrap();
    let added = name_claim(0x2000, "added", SourceClass::DebugInformation);
    let added_file = EntityFile::builder()
        .element(element(0x2000))
        .claims([added.clone()])
        .build()
        .unwrap();
    replace_file(&project.file_of(0x2000), &added_file.to_bytes().unwrap()).unwrap();

    let outcome = import(&project);

    assert_eq!(outcome.sequence(), Some(Sequence::new(2)));
    let entry = project.journal.entry(Sequence::new(2)).unwrap().unwrap();
    assert_eq!(entry.operation(), OperationKind::ExternalImport);
    assert_eq!(entry.attribution(), &external());
    assert_eq!(entry.changes().len(), 2);
    assert_eq!(project.journal.entity(element(0x1000)).unwrap(), outside);
    assert_eq!(project.journal.entity(element(0x2000)).unwrap(), added_file);
    assert_eq!(
        project.read_file(0x1000).unwrap(),
        outside.to_bytes().unwrap()
    );
}

#[test]
fn a_file_deleted_outside_the_project_is_imported_as_an_empty_file() {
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
    fs::remove_file(project.file_of(0x1000)).unwrap();

    assert!(matches!(import(&project), AppendOutcome::Committed { .. }));

    assert!(project.journal.entity(element(0x1000)).unwrap().is_empty());
    assert!(project.read_file(0x1000).is_none());
}

#[test]
fn a_file_that_does_not_import_is_left_alone_and_keeps_its_last_good_content() {
    let project = Project::new();
    let claim = name_claim(0x1000, "good", SourceClass::HumanDecision);
    project
        .journal
        .append(&assert_request(std::slice::from_ref(&claim)))
        .unwrap()
        .continue_value()
        .expect("append completed");
    let other = name_claim(0x2000, "other", SourceClass::HumanDecision);
    let other_file = EntityFile::builder()
        .element(element(0x2000))
        .claims([other])
        .build()
        .unwrap();
    replace_file(&project.file_of(0x2000), &other_file.to_bytes().unwrap()).unwrap();
    fs::write(project.file_of(0x1000), "this is not a claim record\n").unwrap();

    let tree = read_tree(&project);
    assert_eq!(tree.rejected().len(), 1);
    let outcome = project
        .journal
        .import_external(&tree, None, external())
        .unwrap()
        .continue_value()
        .expect("import completed");

    assert!(matches!(outcome, AppendOutcome::Committed { .. }));
    assert_eq!(
        project.journal.entity(element(0x1000)).unwrap().claims(),
        [claim]
    );
    assert_eq!(project.journal.entity(element(0x2000)).unwrap(), other_file);
    assert_eq!(
        fs::read_to_string(project.file_of(0x1000)).unwrap(),
        "this is not a claim record\n"
    );
}

#[test]
fn an_imported_entry_can_be_undone_like_any_other() {
    let project = Project::new();
    let original = name_claim(0x1000, "original", SourceClass::HumanDecision);
    project
        .journal
        .append(&assert_request(std::slice::from_ref(&original)))
        .unwrap()
        .continue_value()
        .expect("append completed");
    let before = project.journal.entity(element(0x1000)).unwrap();
    let outside = EntityFile::builder()
        .element(element(0x1000))
        .claims([name_claim(0x1000, "outside", SourceClass::DebugInformation)])
        .build()
        .unwrap();
    fs::write(project.file_of(0x1000), outside.to_bytes().unwrap()).unwrap();
    import(&project);

    project
        .journal
        .revert(Sequence::new(2), None, person())
        .unwrap()
        .continue_value()
        .expect("revert completed");

    assert_eq!(project.journal.entity(element(0x1000)).unwrap(), before);
    assert_eq!(
        project.read_file(0x1000).unwrap(),
        before.to_bytes().unwrap()
    );
}

#[test]
fn the_imported_entry_records_the_revision_it_was_made_on() {
    let project = Project::new();
    let outside = EntityFile::builder()
        .element(element(0x1000))
        .claims([name_claim(0x1000, "outside", SourceClass::DebugInformation)])
        .build()
        .unwrap();
    replace_file(&project.file_of(0x1000), &outside.to_bytes().unwrap()).unwrap();
    let tree = read_tree(&project);

    project
        .journal
        .import_external(&tree, Some(revision("tip")), external())
        .unwrap()
        .continue_value()
        .expect("import completed");

    let entry = project.journal.entry(Sequence::new(1)).unwrap().unwrap();
    assert_eq!(entry.base(), Some(&revision("tip")));
}
