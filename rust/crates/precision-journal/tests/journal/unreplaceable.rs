//! A file that cannot be replaced without losing its rights refuses the command, and the project goes on.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use precision_attribution::TrackingLevel;
use precision_claims::SourceClass;
use precision_journal::{JournalError, Sequence};
use precision_project_format::{EntityFile, FileChangeRefusal, TreeReader};
use precision_resource_bounds::ResourceBounds;

use crate::common::{Project, assert_request, attribution, element, name_claim};

/// Address of the entity whose file is closed.
const ADDRESS: u64 = 0x1000;

/// Runs `icacls` on `path`: Windows offers no way to edit rights to a program without unsafe code.
fn icacls(path: &Path, arguments: &[&str]) {
    let output = Command::new("icacls")
        .arg(path)
        .args(arguments)
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
}

/// A project whose entry 1 wrote a file that its directory lets no new file take the rights of.
fn project_with_a_closed_file() -> (Project, PathBuf) {
    let project = Project::new();
    let first = name_claim(ADDRESS, "first", SourceClass::HumanDecision);
    project
        .journal
        .append(&assert_request(&[first]))
        .unwrap()
        .continue_value()
        .expect("append completed");
    let path = project.file_of(ADDRESS);
    let account = format!(
        "{}\\{}",
        env::var("USERDOMAIN").unwrap(),
        env::var("USERNAME").unwrap()
    );
    let full = format!("{account}:(F)");
    icacls(&path, &["/inheritance:r", "/grant:r", &full]);
    // A new file of this directory lets neither its account nor its owner change its rights.
    let inherited = format!("{account}:(OI)(IO)(M)");
    let owner = "*S-1-3-4:(OI)(IO)(M)";
    icacls(
        path.parent().unwrap(),
        &["/inheritance:r", "/grant:r", &full, &inherited, owner],
    );
    (project, path)
}

#[test]
fn a_command_on_a_file_whose_rights_cannot_be_carried_is_not_recorded() {
    let (project, path) = project_with_a_closed_file();
    let held = fs::read(&path).unwrap();
    let second = name_claim(ADDRESS, "second", SourceClass::HumanDecision);

    let error = project
        .journal
        .append(&assert_request(&[second]))
        .unwrap_err();

    let JournalError::Unreplaceable {
        path: refused,
        source,
    } = &error
    else {
        panic!("a refused file is required: {error:?}");
    };
    assert_eq!(refused, &path);
    assert!(
        matches!(
            FileChangeRefusal::carried_by(source),
            Some(FileChangeRefusal::RightsNotCarried { .. })
        ),
        "{source:?}"
    );
    assert_eq!(fs::read(&path).unwrap(), held);
    assert_eq!(fs::read_dir(path.parent().unwrap()).unwrap().count(), 1);
    let project = project.reopened();
    assert_eq!(project.journal.last_sequence().unwrap(), Sequence::new(1));
    assert_eq!(
        project.journal.materialized_through().unwrap(),
        Sequence::new(1)
    );
}

#[test]
fn an_edit_made_by_hand_to_such_a_file_is_imported() {
    let (project, path) = project_with_a_closed_file();
    let outside = EntityFile::builder()
        .element(element(ADDRESS))
        .claims([name_claim(
            ADDRESS,
            "by hand",
            SourceClass::DebugInformation,
        )])
        .build()
        .unwrap();
    // Written in place, as an editor or a checkout of the file does.
    fs::write(&path, outside.to_bytes().unwrap()).unwrap();
    let tree = TreeReader::new(&ResourceBounds::default())
        .read(&project.root())
        .unwrap();

    let outcome = project
        .journal
        .import_external(
            &tree,
            None,
            attribution(TrackingLevel::Complete, "vcs-external", "vcs-external"),
        )
        .unwrap()
        .continue_value()
        .expect("import completed");

    assert_eq!(outcome.sequence(), Some(Sequence::new(2)));
    assert_eq!(project.journal.entity(element(ADDRESS)).unwrap(), outside);
    assert_eq!(
        project.journal.materialized_through().unwrap(),
        Sequence::new(2)
    );
    assert_eq!(fs::read(&path).unwrap(), outside.to_bytes().unwrap());
}
