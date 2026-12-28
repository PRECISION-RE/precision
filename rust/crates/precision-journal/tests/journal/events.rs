//! Change events keyed by sequence number.

use precision_claims::SourceClass;
use precision_journal::{OperationKind, Sequence};

use crate::common::{Project, assert_request, element, name_claim, person};

#[test]
fn a_subscriber_receives_one_event_per_entry_in_order() {
    let project = Project::new();
    let events = project.journal.subscribe();

    assert!(matches!(
        project
            .journal
            .append(&assert_request(&[
                name_claim(0x2000, "b", SourceClass::HumanDecision),
                name_claim(0x1000, "a", SourceClass::HumanDecision),
            ]))
            .unwrap(),
        std::ops::ControlFlow::Continue(_)
    ));
    assert!(matches!(
        project
            .journal
            .append(&assert_request(&[name_claim(
                0x3000,
                "c",
                SourceClass::HumanDecision,
            )]))
            .unwrap(),
        std::ops::ControlFlow::Continue(_)
    ));

    let first = events.try_recv().unwrap();
    assert_eq!(first.sequence(), Sequence::new(1));
    assert_eq!(first.elements(), [element(0x1000), element(0x2000)]);
    assert_eq!(first.attribution(), &person());
    assert_eq!(first.operation(), OperationKind::Edit);
    let second = events.try_recv().unwrap();
    assert_eq!(second.sequence(), Sequence::new(2));
    assert!(events.try_recv().is_err());
}

#[test]
fn an_edit_that_changes_nothing_sends_no_event() {
    let project = Project::new();
    let claim = name_claim(0x1000, "a", SourceClass::HumanDecision);
    assert!(matches!(
        project
            .journal
            .append(&assert_request(std::slice::from_ref(&claim)))
            .unwrap(),
        std::ops::ControlFlow::Continue(_)
    ));
    let events = project.journal.subscribe();

    assert!(matches!(
        project
            .journal
            .append(&assert_request(std::slice::from_ref(&claim)))
            .unwrap(),
        std::ops::ControlFlow::Continue(_)
    ));

    assert!(events.try_recv().is_err());
}

#[test]
fn a_reverting_entry_announces_that_it_reverts() {
    let project = Project::new();
    assert!(matches!(
        project
            .journal
            .append(&assert_request(&[name_claim(
                0x1000,
                "a",
                SourceClass::HumanDecision,
            )]))
            .unwrap(),
        std::ops::ControlFlow::Continue(_)
    ));
    let events = project.journal.subscribe();

    assert!(matches!(
        project
            .journal
            .revert(Sequence::new(1), None, person())
            .unwrap(),
        std::ops::ControlFlow::Continue(_)
    ));

    let event = events.try_recv().unwrap();
    assert_eq!(
        event.operation(),
        OperationKind::Revert {
            of: Sequence::new(1)
        }
    );
}

#[test]
fn a_dropped_subscriber_does_not_stop_the_others() {
    let project = Project::new();
    let dropped = project.journal.subscribe();
    let kept = project.journal.subscribe();
    drop(dropped);

    assert!(matches!(
        project
            .journal
            .append(&assert_request(&[name_claim(
                0x1000,
                "a",
                SourceClass::HumanDecision,
            )]))
            .unwrap(),
        std::ops::ControlFlow::Continue(_)
    ));

    assert_eq!(kept.try_recv().unwrap().sequence(), Sequence::new(1));
}

#[test]
fn a_subscriber_that_missed_events_catches_up_from_the_entries() {
    let project = Project::new();
    for index in 0..3_u64 {
        assert!(matches!(
            project
                .journal
                .append(&assert_request(&[name_claim(
                    0x1000 + index,
                    "n",
                    SourceClass::HumanDecision,
                )]))
                .unwrap(),
            std::ops::ControlFlow::Continue(_)
        ));
    }
    let events = project.journal.subscribe();
    assert!(matches!(
        project
            .journal
            .append(&assert_request(&[name_claim(
                0x9000,
                "late",
                SourceClass::HumanDecision,
            )]))
            .unwrap(),
        std::ops::ControlFlow::Continue(_)
    ));

    let seen = events.try_recv().unwrap().sequence();
    let missed = project.journal.entries_from(Sequence::new(1), 10).unwrap();

    assert_eq!(seen, Sequence::new(4));
    assert_eq!(missed.len(), 4);
}
