//! The entry a revert inverts is chosen while no other change can be recorded.

use std::convert::Infallible;
use std::thread;
use std::time::Duration;

use precision_claims::SourceClass;
use precision_journal::Sequence;

use crate::common::{Project, assert_request, name_claim, person};

/// Long enough for an append that nothing holds back to end.
const UNHELD_APPEND: Duration = Duration::from_millis(500);

#[test]
fn no_change_is_recorded_between_the_choice_of_a_revert_and_the_revert() {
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
    let later = assert_request(&[name_claim(0x2000, "later", SourceClass::HumanDecision)]);

    thread::scope(|scope| {
        let mut waiting = None;
        let reverted = project
            .journal
            .revert_chosen(None, person(), || {
                let other = scope.spawn(|| project.journal.append(&later));
                thread::sleep(UNHELD_APPEND);
                assert!(
                    !other.is_finished(),
                    "a change was recorded during the choice"
                );
                waiting = Some(other);
                Ok::<_, Infallible>(Sequence::new(1))
            })
            .unwrap();

        reverted
            .unwrap()
            .continue_value()
            .expect("revert completed");
        waiting
            .unwrap()
            .join()
            .unwrap()
            .unwrap()
            .continue_value()
            .expect("append completed");
    });

    let entries = project.journal.entries_from(Sequence::new(1), 8).unwrap();
    assert_eq!(entries.len(), 3);
    assert_eq!(
        entries[1].operation(),
        precision_journal::OperationKind::Revert {
            of: Sequence::new(1)
        }
    );
}
