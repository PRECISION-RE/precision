//! The checkpoint ledger: runs that never mix attribution tuples, durable intent, then the recorded commit.

use precision_attribution::{TrackedAttribution, TrackingLevel};
use precision_claims::SourceClass;
use precision_journal::{CheckpointState, JournalError, Sequence};
use proptest::prelude::*;

use crate::common::{Project, assert_edit, attribution, name_claim, request, revision};

fn append_by(project: &Project, number: u64, who: &TrackedAttribution) {
    let claim = name_claim(
        0x1000 + number,
        &format!("name{number}"),
        SourceClass::HumanDecision,
    );
    assert!(matches!(
        project
            .journal
            .append(&request(who.clone(), vec![assert_edit(&claim)]))
            .unwrap(),
        std::ops::ControlFlow::Continue(_)
    ));
}

fn alice() -> TrackedAttribution {
    attribution(TrackingLevel::Complete, "cli", "alice")
}

fn bob() -> TrackedAttribution {
    attribution(TrackingLevel::Complete, "cli", "bob")
}

#[test]
fn a_journal_without_entries_has_nothing_to_checkpoint() {
    let project = Project::new();
    assert_eq!(project.journal.plan_checkpoint().unwrap(), None);
}

#[test]
fn a_checkpoint_covers_the_run_of_entries_with_one_attribution_and_stops_at_the_next_tuple() {
    let project = Project::new();
    append_by(&project, 1, &alice());
    append_by(&project, 2, &alice());
    append_by(&project, 3, &bob());
    append_by(&project, 4, &alice());

    let plan = project.journal.plan_checkpoint().unwrap().unwrap();

    assert_eq!(plan.range().first(), Sequence::new(1));
    assert_eq!(plan.range().last(), Sequence::new(2));
    assert_eq!(plan.attribution(), &alice());
}

#[test]
fn the_next_checkpoint_starts_after_the_recorded_one() {
    let project = Project::new();
    append_by(&project, 1, &alice());
    append_by(&project, 2, &bob());
    let first_plan = project.journal.plan_checkpoint().unwrap().unwrap();
    let intent = project.journal.begin_checkpoint(&first_plan, None).unwrap();
    project
        .journal
        .record_checkpoint(intent.number(), revision("commit-1"))
        .unwrap();

    let second_plan = project.journal.plan_checkpoint().unwrap().unwrap();

    assert_eq!(second_plan.range().first(), Sequence::new(2));
    assert_eq!(second_plan.range().last(), Sequence::new(2));
    assert_eq!(second_plan.attribution(), &bob());
    assert_eq!(
        project.journal.checkpointed_through().unwrap(),
        Sequence::new(1)
    );
}

#[test]
fn nothing_is_left_to_checkpoint_after_every_entry_is_covered() {
    let project = Project::new();
    append_by(&project, 1, &alice());
    let plan = project.journal.plan_checkpoint().unwrap().unwrap();
    let intent = project.journal.begin_checkpoint(&plan, None).unwrap();
    project
        .journal
        .record_checkpoint(intent.number(), revision("commit-1"))
        .unwrap();

    assert_eq!(project.journal.plan_checkpoint().unwrap(), None);
}

#[test]
fn the_intent_is_durable_before_the_commit_exists_and_survives_a_restart() {
    let project = Project::new();
    append_by(&project, 1, &alice());
    let plan = project.journal.plan_checkpoint().unwrap().unwrap();

    let intent = project
        .journal
        .begin_checkpoint(&plan, Some(revision("parent")))
        .unwrap();
    assert_eq!(intent.state(), CheckpointState::Intent);
    assert_eq!(intent.parent(), Some(&revision("parent")));
    assert_eq!(intent.commit(), None);

    let project = project.reopened();
    let pending = project.journal.pending_checkpoint().unwrap().unwrap();
    assert_eq!(pending, intent);
    assert_eq!(project.journal.last_recorded_checkpoint().unwrap(), None);
}

#[test]
fn recording_the_commit_completes_the_checkpoint_and_covers_its_entries() {
    let project = Project::new();
    append_by(&project, 1, &alice());
    append_by(&project, 2, &alice());
    let plan = project.journal.plan_checkpoint().unwrap().unwrap();
    let intent = project.journal.begin_checkpoint(&plan, None).unwrap();

    let recorded = project
        .journal
        .record_checkpoint(intent.number(), revision("commit-1"))
        .unwrap();

    assert_eq!(recorded.state(), CheckpointState::Recorded);
    assert_eq!(recorded.commit(), Some(&revision("commit-1")));
    assert_eq!(recorded.range(), plan.range());
    assert_eq!(project.journal.pending_checkpoint().unwrap(), None);
    assert_eq!(
        project.journal.last_recorded_checkpoint().unwrap(),
        Some(recorded)
    );
    assert_eq!(
        project.journal.checkpointed_through().unwrap(),
        Sequence::new(2)
    );
}

#[test]
fn a_second_checkpoint_cannot_begin_while_one_waits_for_its_commit() {
    let project = Project::new();
    append_by(&project, 1, &alice());
    let plan = project.journal.plan_checkpoint().unwrap().unwrap();
    let intent = project.journal.begin_checkpoint(&plan, None).unwrap();

    let error = project.journal.begin_checkpoint(&plan, None).unwrap_err();

    assert!(matches!(
        error,
        JournalError::CheckpointInProgress { number } if number == intent.number()
    ));
}

#[test]
fn only_a_checkpoint_with_an_intent_can_be_recorded_or_abandoned() {
    let project = Project::new();
    append_by(&project, 1, &alice());
    let plan = project.journal.plan_checkpoint().unwrap().unwrap();
    let intent = project.journal.begin_checkpoint(&plan, None).unwrap();
    project
        .journal
        .record_checkpoint(intent.number(), revision("c"))
        .unwrap();

    assert!(matches!(
        project
            .journal
            .record_checkpoint(intent.number(), revision("again")),
        Err(JournalError::NoCheckpointPending { .. })
    ));
    assert!(matches!(
        project.journal.abandon_checkpoint(intent.number()),
        Err(JournalError::NoCheckpointPending { .. })
    ));
    assert!(matches!(
        project
            .journal
            .record_checkpoint(Sequence::new(9), revision("c")),
        Err(JournalError::NoCheckpointPending { .. })
    ));
}

#[test]
fn an_abandoned_intent_frees_the_ledger_and_covers_nothing() {
    let project = Project::new();
    append_by(&project, 1, &alice());
    let plan = project.journal.plan_checkpoint().unwrap().unwrap();
    let intent = project.journal.begin_checkpoint(&plan, None).unwrap();

    project.journal.abandon_checkpoint(intent.number()).unwrap();

    assert_eq!(project.journal.pending_checkpoint().unwrap(), None);
    assert_eq!(
        project.journal.checkpointed_through().unwrap(),
        Sequence::NONE
    );
    let again = project.journal.begin_checkpoint(&plan, None).unwrap();
    assert_eq!(again.range(), plan.range());
}

#[test]
fn checkpoint_numbers_follow_each_other() {
    let project = Project::new();
    append_by(&project, 1, &alice());
    append_by(&project, 2, &bob());
    let mut numbers = Vec::new();
    while let Some(plan) = project.journal.plan_checkpoint().unwrap() {
        let intent = project.journal.begin_checkpoint(&plan, None).unwrap();
        numbers.push(intent.number().get());
        project
            .journal
            .record_checkpoint(intent.number(), revision("c"))
            .unwrap();
    }
    assert_eq!(numbers, [1, 2]);
}

fn who(index: u8) -> TrackedAttribution {
    attribution(TrackingLevel::Complete, "cli", &format!("author-{index}"))
}

proptest! {
    // Each case writes a project to disk with a durable commit per entry, so few cases are drawn.
    #![proptest_config(ProptestConfig::with_cases(16))]

    #[test]
    fn checkpoints_partition_the_entries_into_runs_of_one_attribution(
        authors in prop::collection::vec(0_u8..3, 1..14)
    ) {
        let project = Project::new();
        for (index, author) in authors.iter().enumerate() {
            append_by(&project, index as u64, &who(*author));
        }

        let mut covered = Vec::new();
        while let Some(plan) = project.journal.plan_checkpoint().unwrap() {
            let range = plan.range();
            let entries = project
                .journal
                .entries_from(range.first(), usize::try_from(range.last().get() - range.first().get() + 1).unwrap())
                .unwrap();
            prop_assert!(entries.iter().all(|entry| entry.attribution() == plan.attribution()));
            covered.extend(entries.iter().map(|entry| entry.sequence().get()));
            let intent = project.journal.begin_checkpoint(&plan, None).unwrap();
            project.journal.record_checkpoint(intent.number(), revision("c")).unwrap();
        }

        let expected: Vec<u64> = (1..=authors.len() as u64).collect();
        prop_assert_eq!(covered, expected);
        let runs = authors.windows(2).filter(|pair| pair[0] != pair[1]).count() + 1;
        let recorded = project.journal.last_recorded_checkpoint().unwrap().unwrap();
        prop_assert_eq!(usize::try_from(recorded.number().get()).unwrap(), runs);
    }
}
