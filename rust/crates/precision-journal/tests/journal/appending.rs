//! Appending edits: what the journal records, what reaches the tree and what is refused.

use precision_claims::{ClaimStatus, SourceClass};
use precision_journal::{
    AppendOutcome, ClaimEdit, EntityEdit, JournalError, OperationKind, Sequence,
};
use precision_project_format::EntityFile;

use crate::common::{
    Project, assert_edit, assert_request, element, element_of, name_claim, name_claim_on,
    other_input, person, request,
};

#[test]
fn an_appended_edit_is_in_the_journal_the_index_and_the_tree() {
    let project = Project::new();
    let claim = name_claim(0x1000, "WinMain", SourceClass::DebugInformation);

    let outcome = project
        .journal
        .append(&assert_request(std::slice::from_ref(&claim)))
        .unwrap()
        .continue_value()
        .expect("append completed");

    assert_eq!(
        outcome,
        AppendOutcome::Committed {
            sequence: Sequence::new(1)
        }
    );
    let entry = project.journal.entry(Sequence::new(1)).unwrap().unwrap();
    assert_eq!(entry.operation(), OperationKind::Edit);
    assert_eq!(entry.attribution(), &person());
    assert_eq!(entry.changes().len(), 1);
    assert!(entry.changes()[0].before_file().unwrap().is_empty());
    assert_eq!(
        entry.changes()[0].after_file().unwrap().claims(),
        std::slice::from_ref(&claim)
    );

    let file = project.journal.entity(element(0x1000)).unwrap();
    assert_eq!(file.claims(), [claim]);
    assert_eq!(project.read_file(0x1000).unwrap(), file.to_bytes().unwrap());
    assert_eq!(
        project.journal.materialized_through().unwrap(),
        Sequence::new(1)
    );
}

#[test]
fn entries_are_numbered_in_order_and_each_builds_on_the_files_the_last_left() {
    let project = Project::new();
    let first = name_claim(0x1000, "first", SourceClass::DebugInformation);
    let second = name_claim(0x1000, "second", SourceClass::AnalysisHeuristic);

    project
        .journal
        .append(&assert_request(std::slice::from_ref(&first)))
        .unwrap()
        .continue_value()
        .expect("append completed");
    let outcome = project
        .journal
        .append(&assert_request(std::slice::from_ref(&second)))
        .unwrap()
        .continue_value()
        .expect("append completed");

    assert_eq!(outcome.sequence(), Some(Sequence::new(2)));
    let entry = project.journal.entry(Sequence::new(2)).unwrap().unwrap();
    assert_eq!(
        entry.changes()[0].before_file().unwrap().claims(),
        std::slice::from_ref(&first)
    );
    let file = project.journal.entity(element(0x1000)).unwrap();
    assert_eq!(file.claims().len(), 2);
    assert_eq!(project.journal.last_sequence().unwrap(), Sequence::new(2));
}

#[test]
fn one_request_may_edit_several_elements_in_one_entry_sorted_by_element() {
    let project = Project::new();
    let high = name_claim(0x3000, "high", SourceClass::DebugInformation);
    let low = name_claim(0x1000, "low", SourceClass::DebugInformation);

    project
        .journal
        .append(&assert_request(&[high.clone(), low.clone()]))
        .unwrap()
        .continue_value()
        .expect("append completed");

    let entry = project.journal.entry(Sequence::new(1)).unwrap().unwrap();
    let elements: Vec<_> = entry
        .changes()
        .iter()
        .map(precision_journal::EntityChange::element)
        .collect();
    assert_eq!(elements, [element(0x1000), element(0x3000)]);
    assert!(project.read_file(0x1000).is_some());
    assert!(project.read_file(0x3000).is_some());
}

#[test]
fn the_same_address_of_two_inputs_is_two_files_of_one_entry() {
    let project = Project::new();
    let here = name_claim(0x1000, "here", SourceClass::DebugInformation);
    let there = name_claim_on(
        other_input(),
        0x1000,
        "there",
        SourceClass::DebugInformation,
    );

    project
        .journal
        .append(&assert_request(&[here.clone(), there.clone()]))
        .unwrap()
        .continue_value()
        .expect("append completed");

    let entry = project.journal.entry(Sequence::new(1)).unwrap().unwrap();
    assert_eq!(entry.changes().len(), 2);
    assert_eq!(
        project.journal.entity(element(0x1000)).unwrap().claims(),
        [here]
    );
    let other_element = element_of(other_input(), 0x1000);
    assert_eq!(
        project.journal.entity(other_element).unwrap().claims(),
        [there]
    );
    assert_ne!(
        project.read_file(0x1000).unwrap(),
        project.read_file_of(other_element).unwrap()
    );
    let listed: Vec<_> = project
        .journal
        .entities()
        .unwrap()
        .iter()
        .map(EntityFile::element)
        .collect();
    let mut sorted = listed.clone();
    sorted.sort_unstable();
    assert_eq!(listed, sorted);
    assert_eq!(listed.len(), 2);
}

#[test]
fn undoing_an_entry_restores_the_files_of_every_input_it_touched() {
    let project = Project::new();
    let here = name_claim(0x1000, "here", SourceClass::DebugInformation);
    let there = name_claim_on(
        other_input(),
        0x1000,
        "there",
        SourceClass::DebugInformation,
    );
    project
        .journal
        .append(&assert_request(&[here, there]))
        .unwrap()
        .continue_value()
        .expect("append completed");

    project
        .journal
        .revert(Sequence::new(1), None, person())
        .unwrap()
        .continue_value()
        .expect("revert completed");

    assert_eq!(project.journal.entities().unwrap().len(), 0);
    assert!(project.read_file(0x1000).is_none());
    assert!(
        project
            .read_file_of(element_of(other_input(), 0x1000))
            .is_none()
    );
}

#[test]
fn edits_of_one_element_in_one_request_apply_in_order() {
    let project = Project::new();
    let claim = name_claim(0x1000, "name", SourceClass::DebugInformation);
    let edits = vec![EntityEdit::new(
        element(0x1000),
        vec![
            ClaimEdit::assert(claim.clone()),
            ClaimEdit::retract(claim.id()),
        ],
    )];

    project
        .journal
        .append(&request(person(), edits))
        .unwrap()
        .continue_value()
        .expect("append completed");

    let file = project.journal.entity(element(0x1000)).unwrap();
    assert_eq!(file.claims().len(), 1);
    assert_eq!(file.claims()[0].status(), ClaimStatus::Retracted);
}

#[test]
fn a_retraction_keeps_the_claim_in_the_file() {
    let project = Project::new();
    let claim = name_claim(0x1000, "name", SourceClass::DebugInformation);
    project
        .journal
        .append(&assert_request(std::slice::from_ref(&claim)))
        .unwrap()
        .continue_value()
        .expect("append completed");

    let retraction = request(
        person(),
        vec![EntityEdit::new(
            element(0x1000),
            vec![ClaimEdit::retract(claim.id())],
        )],
    );
    project
        .journal
        .append(&retraction)
        .unwrap()
        .continue_value()
        .expect("append completed");

    let file = project.journal.entity(element(0x1000)).unwrap();
    assert_eq!(file.claims(), [claim.retracted()]);
    let bytes = project.read_file(0x1000).unwrap();
    assert!(
        String::from_utf8(bytes)
            .unwrap()
            .contains("\"status\":\"retracted\"")
    );
}

#[test]
fn an_edit_that_changes_nothing_appends_no_entry() {
    let project = Project::new();
    let claim = name_claim(0x1000, "name", SourceClass::DebugInformation);
    project
        .journal
        .append(&assert_request(std::slice::from_ref(&claim)))
        .unwrap()
        .continue_value()
        .expect("append completed");

    let again = project
        .journal
        .append(&assert_request(std::slice::from_ref(&claim)))
        .unwrap()
        .continue_value()
        .expect("append completed");

    assert_eq!(again, AppendOutcome::Unchanged);
    assert_eq!(project.journal.last_sequence().unwrap(), Sequence::new(1));
    let empty = project
        .journal
        .append(&request(person(), Vec::new()))
        .unwrap()
        .continue_value()
        .expect("append completed");
    assert_eq!(empty, AppendOutcome::Unchanged);
}

#[test]
fn retracting_a_claim_the_file_does_not_hold_is_refused_and_writes_nothing() {
    let project = Project::new();
    let kept = name_claim(0x2000, "kept", SourceClass::DebugInformation);
    let unknown = name_claim(0x1000, "unknown", SourceClass::DebugInformation);
    let edits = vec![
        assert_edit(&kept),
        EntityEdit::new(element(0x1000), vec![ClaimEdit::retract(unknown.id())]),
    ];

    let error = project
        .journal
        .append(&request(person(), edits))
        .unwrap_err();

    assert!(matches!(
        error,
        JournalError::UnknownClaim { claim, .. } if claim == unknown.id()
    ));
    assert_eq!(project.journal.last_sequence().unwrap(), Sequence::NONE);
    assert_eq!(
        project.journal.entities().unwrap(),
        Vec::<precision_project_format::EntityFile>::new()
    );
    assert!(project.read_file(0x2000).is_none());
}

#[test]
fn a_claim_about_another_element_than_the_edit_names_is_refused() {
    let project = Project::new();
    let claim = name_claim(0x2000, "elsewhere", SourceClass::DebugInformation);
    let edits = vec![EntityEdit::new(
        element(0x1000),
        vec![ClaimEdit::assert(claim)],
    )];

    let error = project
        .journal
        .append(&request(person(), edits))
        .unwrap_err();

    assert!(matches!(error, JournalError::EntityFile(_)));
    assert_eq!(project.journal.last_sequence().unwrap(), Sequence::NONE);
}

#[test]
fn the_entries_survive_closing_and_reopening_the_journal() {
    let project = Project::new();
    let claim = name_claim(0x1000, "name", SourceClass::DebugInformation);
    project
        .journal
        .append(&assert_request(std::slice::from_ref(&claim)))
        .unwrap()
        .continue_value()
        .expect("append completed");

    let project = project.reopened();

    assert_eq!(project.journal.last_sequence().unwrap(), Sequence::new(1));
    assert_eq!(
        project.journal.entity(element(0x1000)).unwrap().claims(),
        [claim]
    );
}

#[test]
fn the_current_files_are_listed_sorted_by_element() {
    let project = Project::new();
    project
        .journal
        .append(&assert_request(&[
            name_claim(0x3000, "c", SourceClass::DebugInformation),
            name_claim(0x1000, "a", SourceClass::DebugInformation),
            name_claim(0x2000, "b", SourceClass::DebugInformation),
        ]))
        .unwrap()
        .continue_value()
        .expect("append completed");

    let files = project.journal.entities().unwrap();

    let elements: Vec<_> = files.iter().map(EntityFile::element).collect();
    assert_eq!(
        elements,
        [element(0x1000), element(0x2000), element(0x3000)]
    );
}

#[test]
fn entries_are_read_in_pages_from_a_sequence_number() {
    let project = Project::new();
    for index in 0..5_u64 {
        let claim = name_claim(
            0x1000 + index,
            &format!("n{index}"),
            SourceClass::DebugInformation,
        );
        project
            .journal
            .append(&assert_request(&[claim]))
            .unwrap()
            .continue_value()
            .expect("append completed");
    }

    let page = project.journal.entries_from(Sequence::new(2), 2).unwrap();

    let sequences: Vec<u64> = page.iter().map(|entry| entry.sequence().get()).collect();
    assert_eq!(sequences, [2, 3]);
    let tail = project.journal.entries_from(Sequence::new(5), 10).unwrap();
    assert_eq!(tail.len(), 1);
    let beyond = project.journal.entries_from(Sequence::new(6), 10).unwrap();
    assert_eq!(beyond, Vec::<precision_journal::JournalEntry>::new());
}

#[test]
fn the_cache_key_changes_with_the_input_the_analyzer_and_the_witness_but_not_with_the_journal() {
    let project = Project::new();
    let producer = |version| {
        precision_claims::Producer::builder()
            .name(precision_claims::ProducerName::new("test-analyzer").unwrap())
            .version(precision_claims::ProducerVersion::new(version).unwrap())
            .build()
    };
    let configuration = precision_journal::CacheConfiguration::of(b"test-options");
    let witness = precision_binary_model::InputIdentity::of_content(b"witness");
    let key = |input, version, witness| {
        project
            .journal
            .cache_key(input, &producer(version), configuration, witness)
            .unwrap()
            .continue_value()
            .expect("cache key projection must complete")
    };
    let before = key(crate::common::input(), "1.0.0", witness);
    assert_eq!(key(crate::common::input(), "1.0.0", witness), before);
    assert_ne!(key(crate::common::input(), "1.0.1", witness), before);
    assert_ne!(
        key(
            crate::common::input(),
            "1.0.0",
            precision_binary_model::InputIdentity::of_content(b"other-witness"),
        ),
        before
    );
    assert_ne!(
        key(
            precision_binary_model::InputIdentity::of_content(b"other-input"),
            "1.0.0",
            witness,
        ),
        before
    );
    project
        .journal
        .append(&assert_request(&[name_claim(
            0x1000,
            "n",
            SourceClass::DebugInformation,
        )]))
        .unwrap()
        .continue_value()
        .expect("append completed");
    assert_eq!(key(crate::common::input(), "1.0.0", witness), before);
}
