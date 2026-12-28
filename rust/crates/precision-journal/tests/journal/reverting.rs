//! Undo and redo: the inverse entry, attributed to whoever reverts, and the refusal when the files changed since.

use precision_attribution::TrackingLevel;
use precision_claims::{ClaimStatus, SourceClass};
use precision_journal::{
    AppendOutcome, ClaimEdit, EntityEdit, JournalError, OperationKind, Sequence,
};
use precision_project_format::{EntityPath, ProjectFile};

use crate::common::{
    Project, assert_request, attribution, element, name_claim, person, request, revision,
};

#[test]
fn undoing_an_entry_restores_the_files_and_removes_a_file_that_did_not_exist() {
    let project = Project::new();
    let claim = name_claim(0x1000, "name", SourceClass::HumanDecision);
    project
        .journal
        .append(&assert_request(std::slice::from_ref(&claim)))
        .unwrap()
        .continue_value()
        .expect("append completed");
    assert!(project.read_file(0x1000).is_some());
    let reverter = attribution(TrackingLevel::Complete, "mcp", "someone-else");

    let outcome = project
        .journal
        .revert(Sequence::new(1), None, reverter.clone())
        .unwrap()
        .continue_value()
        .expect("revert completed");

    assert_eq!(outcome.sequence(), Some(Sequence::new(2)));
    assert!(project.journal.entity(element(0x1000)).unwrap().is_empty());
    assert!(project.read_file(0x1000).is_none());
    let entry = project.journal.entry(Sequence::new(2)).unwrap().unwrap();
    assert_eq!(
        entry.operation(),
        OperationKind::Revert {
            of: Sequence::new(1)
        }
    );
    assert_eq!(entry.attribution(), &reverter);
}

#[test]
fn redoing_is_reverting_the_undo() {
    let project = Project::new();
    let claim = name_claim(0x1000, "name", SourceClass::HumanDecision);
    project
        .journal
        .append(&assert_request(std::slice::from_ref(&claim)))
        .unwrap()
        .continue_value()
        .expect("append completed");
    project
        .journal
        .revert(Sequence::new(1), None, person())
        .unwrap()
        .continue_value()
        .expect("revert completed");

    project
        .journal
        .revert(Sequence::new(2), None, person())
        .unwrap()
        .continue_value()
        .expect("revert completed");

    assert_eq!(
        project.journal.entity(element(0x1000)).unwrap().claims(),
        [claim]
    );
    assert!(project.read_file(0x1000).is_some());
}

#[test]
fn undoing_a_retraction_makes_the_claim_active_again() {
    let project = Project::new();
    let claim = name_claim(0x1000, "name", SourceClass::HumanDecision);
    project
        .journal
        .append(&assert_request(std::slice::from_ref(&claim)))
        .unwrap()
        .continue_value()
        .expect("append completed");
    project
        .journal
        .append(&request(
            person(),
            vec![EntityEdit::new(
                element(0x1000),
                vec![ClaimEdit::retract(claim.id())],
            )],
        ))
        .unwrap()
        .continue_value()
        .expect("append completed");

    project
        .journal
        .revert(Sequence::new(2), None, person())
        .unwrap()
        .continue_value()
        .expect("revert completed");

    let file = project.journal.entity(element(0x1000)).unwrap();
    assert_eq!(file.claims()[0].status(), ClaimStatus::Active);
}

#[test]
fn an_undo_whose_pre_image_no_longer_matches_is_refused_with_a_typed_conflict() {
    let project = Project::new();
    let first = name_claim(0x1000, "first", SourceClass::HumanDecision);
    let second = name_claim(0x1000, "second", SourceClass::HumanDecision);
    project
        .journal
        .append(&assert_request(std::slice::from_ref(&first)))
        .unwrap()
        .continue_value()
        .expect("append completed");
    project
        .journal
        .append(&assert_request(std::slice::from_ref(&second)))
        .unwrap()
        .continue_value()
        .expect("append completed");
    let before = project.journal.entity(element(0x1000)).unwrap();

    let error = project
        .journal
        .revert(Sequence::new(1), None, person())
        .unwrap_err();

    assert!(matches!(
        error,
        JournalError::RevertConflict { target, file }
            if target == Sequence::new(1)
                && file == ProjectFile::Entity(EntityPath::for_element(element(0x1000)))
    ));
    assert_eq!(project.journal.entity(element(0x1000)).unwrap(), before);
    assert_eq!(project.journal.last_sequence().unwrap(), Sequence::new(2));
}

#[test]
fn an_entry_cannot_be_reverted_twice() {
    let project = Project::new();
    let claim = name_claim(0x1000, "name", SourceClass::HumanDecision);
    project
        .journal
        .append(&assert_request(std::slice::from_ref(&claim)))
        .unwrap()
        .continue_value()
        .expect("append completed");
    project
        .journal
        .revert(Sequence::new(1), None, person())
        .unwrap()
        .continue_value()
        .expect("revert completed");

    let error = project
        .journal
        .revert(Sequence::new(1), None, person())
        .unwrap_err();

    assert!(matches!(error, JournalError::RevertConflict { .. }));
}

#[test]
fn an_entry_that_does_not_exist_cannot_be_reverted() {
    let project = Project::new();
    assert!(matches!(
        project.journal.revert(Sequence::new(9), None, person()),
        Err(JournalError::NoSuchEntry { sequence }) if sequence == Sequence::new(9)
    ));
}

#[test]
fn an_entry_over_several_files_is_reverted_as_a_whole() {
    let project = Project::new();
    let claims = [
        name_claim(0x1000, "a", SourceClass::HumanDecision),
        name_claim(0x2000, "b", SourceClass::HumanDecision),
        name_claim(0x3000, "c", SourceClass::HumanDecision),
    ];
    assert!(
        project
            .journal
            .append(&assert_request(&claims))
            .unwrap()
            .is_continue()
    );

    let outcome = project
        .journal
        .revert(Sequence::new(1), Some(revision("abc")), person())
        .unwrap()
        .continue_value()
        .expect("revert completed");

    assert!(matches!(outcome, AppendOutcome::Committed { .. }));
    assert_eq!(
        project.journal.entities().unwrap(),
        Vec::<precision_project_format::EntityFile>::new()
    );
    for address in [0x1000, 0x2000, 0x3000] {
        assert!(project.read_file(address).is_none());
    }
    let entry = project.journal.entry(Sequence::new(2)).unwrap().unwrap();
    assert_eq!(entry.base(), Some(&revision("abc")));
    assert_eq!(entry.changes().len(), 3);
}
