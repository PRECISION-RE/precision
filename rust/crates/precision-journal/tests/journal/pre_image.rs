//! An entry replaces a file only over its pre-image: a file changed outside the journal is never overwritten.

use std::fs;

use precision_attribution::TrackingLevel;
use precision_claims::SourceClass;
use precision_journal::{ContentDigest, JournalError, ManifestEdit, RecoveryConflict, Sequence};
use precision_project_format::{EntityFile, ProjectFile, ProjectManifest};
use precision_resource_bounds::ResourceBounds;

use crate::common::{
    Project, assert_request, attribution, element, input, manifest_request, name_claim,
    other_input, person,
};
use crate::review_support::{conflicting_names, current_review, review_append};

#[test]
fn an_entity_changed_outside_the_journal_refuses_an_append_over_it() {
    let project = Project::new();
    let original = name_claim(0x1000, "original", SourceClass::HumanDecision);
    project
        .journal
        .append(&assert_request(std::slice::from_ref(&original)))
        .unwrap()
        .continue_value()
        .expect("append completed");
    let pre_image = EntityFile::builder()
        .element(element(0x1000))
        .claims([original])
        .build()
        .unwrap()
        .to_bytes()
        .unwrap();
    let outside = EntityFile::builder()
        .element(element(0x1000))
        .claims([name_claim(0x1000, "outside", SourceClass::HumanDecision)])
        .build()
        .unwrap()
        .to_bytes()
        .unwrap();
    fs::write(project.file_of(0x1000), &outside).unwrap();

    let edit = name_claim(0x1000, "edited", SourceClass::HumanDecision);
    let error = project
        .journal
        .append(&assert_request(std::slice::from_ref(&edit)))
        .unwrap_err();

    let JournalError::PreImageDiverged(divergence) = &error else {
        panic!("{error:?}");
    };
    assert_eq!(divergence.sequence, Sequence::new(2));
    assert!(matches!(divergence.file, ProjectFile::Entity(_)));
    assert_eq!(divergence.expected, ContentDigest::of(&pre_image));
    assert_eq!(divergence.found, ContentDigest::of(&outside));
    assert_eq!(fs::read(project.file_of(0x1000)).unwrap(), outside);
    assert_eq!(project.journal.last_sequence().unwrap(), Sequence::new(1));
}

#[test]
fn a_manifest_changed_outside_the_journal_refuses_a_manifest_edit_over_it() {
    let project = Project::new();
    project
        .journal
        .append(&manifest_request(
            person(),
            vec![ManifestEdit::add_input(input())],
        ))
        .unwrap()
        .continue_value()
        .expect("append completed");
    let outside = ProjectManifest::builder().build().to_bytes().unwrap();
    fs::write(project.root().join(ProjectFile::manifest_path()), &outside).unwrap();

    let error = project
        .journal
        .append(&manifest_request(
            person(),
            vec![ManifestEdit::add_input(other_input())],
        ))
        .unwrap_err();

    let JournalError::PreImageDiverged(divergence) = &error else {
        panic!("{error:?}");
    };
    assert_eq!(divergence.file, ProjectFile::Manifest);
    assert_eq!(
        fs::read(project.root().join(ProjectFile::manifest_path())).unwrap(),
        outside
    );
    assert_eq!(project.journal.last_sequence().unwrap(), Sequence::new(1));
}

#[test]
fn a_conflict_review_changed_outside_the_journal_refuses_a_review_over_it() {
    let project = conflicting_names(ResourceBounds::default());
    let review = current_review(&project);
    project
        .journal
        .append(&review_append(&review, person()))
        .unwrap()
        .continue_value()
        .expect("append completed");
    let snapshot = project
        .journal
        .conflict_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot completed");
    let reviewed = snapshot.files()[0].path();
    let path = project.root().join(reviewed.relative_path());
    let outside = b"a review written outside the journal\n".to_vec();
    fs::write(&path, &outside).unwrap();
    let last = project.journal.last_sequence().unwrap();

    let error = project
        .journal
        .append(&review_append(
            &review,
            attribution(
                TrackingLevel::Complete,
                "second-reviewer",
                "second-reviewer",
            ),
        ))
        .unwrap_err();

    let JournalError::PreImageDiverged(divergence) = &error else {
        panic!("{error:?}");
    };
    assert_eq!(divergence.file, ProjectFile::Conflict(reviewed));
    assert_eq!(fs::read(&path).unwrap(), outside);
    assert_eq!(project.journal.last_sequence().unwrap(), last);
}

#[test]
fn an_entity_unreadable_at_append_is_refused_at_recovery_when_it_returns_diverged() {
    let project = Project::new();
    let original = name_claim(0x1000, "original", SourceClass::HumanDecision);
    project
        .journal
        .append(&assert_request(std::slice::from_ref(&original)))
        .unwrap()
        .continue_value()
        .expect("append completed");
    let path = project.file_of(0x1000);
    fs::remove_file(&path).unwrap();
    fs::create_dir_all(&path).unwrap();

    let edit = name_claim(0x1000, "edited", SourceClass::HumanDecision);
    let error = project
        .journal
        .append(&assert_request(std::slice::from_ref(&edit)))
        .unwrap_err();

    assert!(matches!(
        &error,
        JournalError::Unwritten { source, .. }
            if matches!(**source, JournalError::PhysicalFileRead { .. })
    ));
    assert_eq!(project.journal.last_sequence().unwrap(), Sequence::new(2));
    assert_eq!(
        project.journal.materialized_through().unwrap(),
        Sequence::new(1)
    );

    fs::remove_dir(&path).unwrap();
    let outside = EntityFile::builder()
        .element(element(0x1000))
        .claims([name_claim(0x1000, "outside", SourceClass::HumanDecision)])
        .build()
        .unwrap()
        .to_bytes()
        .unwrap();
    fs::write(&path, &outside).unwrap();

    let project = project.reopened();
    let memory = precision_resource_bounds::ScopedMemory::new(project.journal.bounds());
    let error = project
        .journal
        .recover(None, &memory, &|| Ok(()))
        .unwrap_err();

    let JournalError::Recovery(conflict) = error else {
        panic!("a recovery conflict expected");
    };
    assert!(matches!(
        *conflict,
        RecoveryConflict::FileDiverged { sequence, file: ProjectFile::Entity(_), .. }
            if sequence == Sequence::new(2)
    ));
    assert_eq!(fs::read(&path).unwrap(), outside);
    assert_eq!(
        project.journal.materialized_through().unwrap(),
        Sequence::new(1)
    );
}

#[test]
fn a_revert_that_removes_an_entity_emptied_outside_is_written() {
    let project = Project::new();
    let claim = name_claim(0x1000, "only", SourceClass::HumanDecision);
    project
        .journal
        .append(&assert_request(std::slice::from_ref(&claim)))
        .unwrap()
        .continue_value()
        .expect("append completed");
    let path = project.file_of(0x1000);
    fs::write(&path, b"").unwrap();

    let outcome = project
        .journal
        .revert(Sequence::new(1), None, person())
        .unwrap()
        .continue_value()
        .expect("revert completed");

    assert_eq!(outcome.sequence(), Some(Sequence::new(2)));
    assert!(!path.exists());
    assert_eq!(
        project.journal.materialized_through().unwrap(),
        Sequence::new(2)
    );
}
