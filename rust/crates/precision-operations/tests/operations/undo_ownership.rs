//! Undo and redo revert what the caller owns; a human reverts any entry.

use std::fmt::Debug;
use std::ops::ControlFlow;

use precision_attribution::{AttributionRecord, TrackingLevel};
use precision_binary_model::InputIdentity;
use precision_claims::{
    EffectiveValue, FactKind, KindPolicy, OverrideTarget, Policy, PrimaryName, SourceActivation,
    SourceClass, SourceSelector,
};
use precision_journal::Sequence;
use precision_operations::{
    ChangeReceipt, ConflictResolutionChoice, OperationError, OperationsConfig,
};

use crate::conflict_support::{journal_error, listing_state, seeded};
use crate::support::{TestOperations, Workspace, code_address, element, human, llm};

/// Offsets in the code of the small image, one for each function a test names.
const FIRST: u64 = 0;
const SECOND: u64 = 1;

/// The human and the agent state the same client, so no test tells them apart by it.
fn person() -> AttributionRecord {
    human("mcp", "alice")
}

fn agent() -> AttributionRecord {
    llm("mcp", "alice", "model-one")
}

fn done<E: Debug>(result: Result<ControlFlow<(), ChangeReceipt>, E>) -> ChangeReceipt {
    result
        .unwrap()
        .continue_value()
        .expect("the change completed")
}

/// A project at `level` with one input a human loaded.
fn loaded(level: TrackingLevel) -> (Workspace, TestOperations, InputIdentity) {
    let workspace = Workspace::new();
    let operations =
        workspace.operations_with(OperationsConfig::builder().tracking_level(level).build());
    let (path, input) = workspace.write_image("small.exe");
    operations
        .load_input(&path, &person())
        .unwrap()
        .continue_value()
        .expect("input loading completed");
    (workspace, operations, input)
}

fn rename(
    operations: &TestOperations,
    input: InputIdentity,
    offset: u64,
    name: &str,
    who: &AttributionRecord,
) -> ChangeReceipt {
    let target = element(input, code_address() + offset);
    done(operations.rename_function(target, name, who))
}

fn name_of(operations: &TestOperations, input: InputIdentity, offset: u64) -> Option<String> {
    let target = element(input, code_address() + offset);
    match operations
        .annotations(target)
        .unwrap()
        .continue_value()
        .expect("annotations completed")
        .name()?
        .value()
    {
        EffectiveValue::Name {
            primary: PrimaryName::Resolved { name },
            ..
        } => Some(name.name().as_str().to_owned()),
        _ => None,
    }
}

fn last(operations: &TestOperations) -> Sequence {
    operations.project().journal().last_sequence().unwrap()
}

/// The sentence of the refusal is the whole of it.
fn assert_says(result: Result<ControlFlow<(), ChangeReceipt>, OperationError>, sentence: &str) {
    assert_eq!(result.unwrap_err().to_string(), sentence);
}

const NO_EDIT_OF_ITS_OWN: &str =
    "there is nothing to undo: no change in effect is recorded as this caller's";
const NO_UNDO_OF_ITS_OWN: &str =
    "there is nothing to redo: no undone change is recorded as this caller's";
const BY_A_HUMAN: &str = "was made by a human";
const NOT_RECORDED: &str = "is not recorded as this caller's";

/// What a call without a target says when `revert`, by `author`, keeps the caller's edit `sequence`.
fn held(operation: &str, sequence: Sequence, revert: Sequence, author: &str) -> String {
    format!(
        "there is nothing this caller may {operation}: the entry {revert}, the latest undo or redo of its entry \
         {sequence}, {author}; to reverse it, a human {operation}es the entry {sequence}"
    )
}

/// What a call that names the edit `sequence` says in the same case.
fn kept(sequence: Sequence, revert: Sequence, author: &str) -> String {
    format!(
        "the entry {revert}, the latest undo or redo of the entry {sequence}, {author}: to reverse it, a human \
         undoes or redoes the entry {sequence}"
    )
}

/// What a call that names the edit of another says.
fn another(sequence: Sequence) -> String {
    format!(
        "the entry {sequence} is not recorded as this caller's, and this caller undoes and redoes only its own"
    )
}

fn in_use(load: Sequence, input: InputIdentity, claims: usize) -> String {
    format!(
        "the entry {load} loaded the input {input}, on which claims that are not recorded as this caller's stand \
         (count: {claims}): while they do, only a human undoes that load"
    )
}

fn inputs(operations: &TestOperations) -> usize {
    operations.status().unwrap().inputs().len()
}

/// A project at `level` with one input an agent loaded, and the entry of that load.
fn loaded_by_the_agent(
    level: TrackingLevel,
) -> (Workspace, TestOperations, InputIdentity, Sequence) {
    let workspace = Workspace::new();
    let operations =
        workspace.operations_with(OperationsConfig::builder().tracking_level(level).build());
    let (path, input) = workspace.write_image("small.exe");
    operations
        .load_input(&path, &agent())
        .unwrap()
        .continue_value()
        .expect("input loading completed");
    let load = last(&operations);
    (workspace, operations, input, load)
}

fn assert_entry_not_owned(
    result: Result<ControlFlow<(), ChangeReceipt>, OperationError>,
    target: Sequence,
) {
    let refusal = result.unwrap_err();
    assert!(
        matches!(refusal, OperationError::EntryNotOwned { sequence } if sequence == target),
        "{refusal:?}"
    );
}

fn assert_revert_not_owned(
    result: Result<ControlFlow<(), ChangeReceipt>, OperationError>,
    target: Sequence,
    head: Sequence,
) {
    let refusal = result.unwrap_err();
    assert!(
        matches!(refusal, OperationError::RevertNotOwned { sequence, revert, .. }
            if sequence == target && revert == head),
        "{refusal:?}"
    );
}

#[test]
fn an_agent_takes_back_its_own_edit_and_leaves_a_later_decision_of_a_human() {
    let (_workspace, operations, input) = loaded(TrackingLevel::Complete);
    let own = rename(&operations, input, FIRST, "own", &agent());
    rename(&operations, input, SECOND, "theirs", &person());

    let undone = done(operations.undo(None, &agent()));

    assert_eq!(undone.claim(), own.claim());
    assert_eq!(name_of(&operations, input, FIRST), None);
    assert_eq!(
        name_of(&operations, input, SECOND).as_deref(),
        Some("theirs")
    );
    done(operations.redo(None, &agent()));
    assert_eq!(name_of(&operations, input, FIRST).as_deref(), Some("own"));
}

#[test]
fn an_agent_with_nothing_of_its_own_is_told_so_and_writes_nothing() {
    let (_workspace, operations, input) = loaded(TrackingLevel::Complete);
    let theirs = rename(&operations, input, FIRST, "theirs", &person()).sequence();

    assert_says(operations.undo(Some(theirs), &agent()), &another(theirs));
    assert!(matches!(
        operations.redo(Some(theirs), &agent()),
        Err(OperationError::NotRedoable { sequence }) if sequence == theirs
    ));
    assert_says(operations.undo(None, &agent()), NO_EDIT_OF_ITS_OWN);
    assert!(matches!(
        operations.redo(None, &agent()),
        Err(OperationError::NothingToRedo)
    ));
    assert_eq!(last(&operations), theirs);
    assert_eq!(
        name_of(&operations, input, FIRST).as_deref(),
        Some("theirs")
    );

    done(operations.undo(Some(theirs), &person()));
    assert!(matches!(
        operations.undo(Some(theirs), &agent()),
        Err(OperationError::AlreadyUndone { sequence }) if sequence == theirs
    ));
    assert_entry_not_owned(operations.redo(Some(theirs), &agent()), theirs);
    assert_says(operations.redo(None, &agent()), NO_UNDO_OF_ITS_OWN);
}

#[test]
fn a_journal_with_no_active_edit_has_nothing_to_undo_for_anyone() {
    let workspace = Workspace::new();
    let operations = workspace.operations();

    for who in [person(), agent()] {
        assert!(matches!(
            operations.undo(None, &who),
            Err(OperationError::NothingToUndo)
        ));
        assert!(matches!(
            operations.redo(None, &who),
            Err(OperationError::NothingToRedo)
        ));
    }
}

#[test]
fn an_agent_does_not_take_back_a_name_under_a_later_human_decision_on_the_same_element() {
    let (_workspace, operations, input) = loaded(TrackingLevel::Complete);
    rename(&operations, input, FIRST, "parse_header", &agent());
    let decided = rename(&operations, input, FIRST, "load_save", &person()).sequence();

    let conflict = operations.undo(None, &agent()).unwrap_err();

    assert!(
        matches!(
            journal_error(&conflict),
            Some(precision_journal::JournalError::RevertConflict { .. })
        ),
        "{conflict:?}"
    );
    assert_entry_not_owned(operations.undo(Some(decided), &agent()), decided);
    assert_eq!(last(&operations), decided);
    assert_eq!(
        name_of(&operations, input, FIRST).as_deref(),
        Some("load_save")
    );
}

#[test]
fn an_agent_never_redoes_what_a_human_undid() {
    let (_workspace, operations, input) = loaded(TrackingLevel::Complete);
    let own = rename(&operations, input, FIRST, "guess", &agent()).sequence();
    let rejected = done(operations.undo(Some(own), &person())).sequence();

    assert_says(
        operations.redo(None, &agent()),
        &held("redo", own, rejected, BY_A_HUMAN),
    );
    assert_says(
        operations.redo(Some(own), &agent()),
        &kept(own, rejected, BY_A_HUMAN),
    );
    assert_revert_not_owned(operations.redo(Some(own), &agent()), own, rejected);
    assert_eq!(last(&operations), rejected);
    assert_eq!(name_of(&operations, input, FIRST), None);
}

#[test]
fn an_agent_never_undoes_what_a_human_redid() {
    let (_workspace, operations, input) = loaded(TrackingLevel::Complete);
    let own = rename(&operations, input, FIRST, "guess", &agent()).sequence();
    done(operations.undo(Some(own), &agent()));
    let restored = done(operations.redo(Some(own), &person())).sequence();

    assert_revert_not_owned(operations.undo(Some(own), &agent()), own, restored);
    assert_says(
        operations.undo(Some(own), &agent()),
        &kept(own, restored, BY_A_HUMAN),
    );
    assert_says(
        operations.undo(None, &agent()),
        &held("undo", own, restored, BY_A_HUMAN),
    );
    assert_eq!(last(&operations), restored);
    assert_eq!(name_of(&operations, input, FIRST).as_deref(), Some("guess"));
    done(operations.undo(Some(own), &person()));
    assert_eq!(name_of(&operations, input, FIRST), None);
}

#[test]
fn an_agent_redoes_its_own_undo_and_undoes_its_own_redo_retraction_included() {
    let (_workspace, operations, input) = loaded(TrackingLevel::Complete);
    let named = rename(&operations, input, FIRST, "own", &agent());
    let target = element(input, code_address() + FIRST);
    let retracted = done(operations.retract_claim(target, named.claim().unwrap(), &agent()));
    assert_eq!(name_of(&operations, input, FIRST), None);

    for chosen in [None, Some(retracted.sequence())] {
        for _ in 0..2 {
            done(operations.undo(chosen, &agent()));
            assert_eq!(name_of(&operations, input, FIRST).as_deref(), Some("own"));
            done(operations.redo(chosen, &agent()));
            assert_eq!(name_of(&operations, input, FIRST), None);
        }
    }
}

#[test]
fn a_human_undoes_and_redoes_the_entry_of_an_agent() {
    let (_workspace, operations, input) = loaded(TrackingLevel::Complete);
    let own = rename(&operations, input, FIRST, "guess", &agent()).sequence();
    done(operations.undo(Some(own), &agent()));

    done(operations.redo(None, &person()));
    assert_eq!(name_of(&operations, input, FIRST).as_deref(), Some("guess"));
    done(operations.undo(None, &person()));
    assert_eq!(name_of(&operations, input, FIRST), None);
    done(operations.redo(Some(own), &person()));
    done(operations.undo(Some(own), &person()));
    assert_eq!(name_of(&operations, input, FIRST), None);
}

#[test]
fn another_identity_owns_nothing_an_agent_made() {
    let (_workspace, operations, input) = loaded(TrackingLevel::Complete);
    let own = rename(&operations, input, FIRST, "own", &agent()).sequence();

    for other in [
        llm("mcp", "alice", "model-two"),
        llm("mcp", "bob", "model-one"),
        llm("cli", "alice", "model-one"),
    ] {
        assert_entry_not_owned(operations.undo(Some(own), &other), own);
        // The entry of another agent is not said to be a human's to reverse: its maker may.
        assert_says(operations.undo(Some(own), &other), &another(own));
        assert!(matches!(
            operations.undo(None, &other),
            Err(OperationError::NoOwnedEditToUndo)
        ));
    }
    assert_eq!(last(&operations), own);
    done(operations.undo(None, &agent()));
}

#[test]
fn a_policy_and_a_source_control_of_a_human_are_never_reverted_by_an_agent() {
    for level in TrackingLevel::ALL {
        let (_workspace, operations, _input) = loaded(level);
        let defaults = Policy::default();
        let policy = Policy::builder()
            .names(
                KindPolicy::builder()
                    .combiner(precision_claims::Combiner::PrimaryWithAliases)
                    .ranking(Vec::new())
                    .build(),
            )
            .comments(defaults.base(FactKind::Comment).clone())
            .build()
            .unwrap();
        let replaced = done(operations.set_arbitration_policy(policy, &person())).sequence();
        let selector = SourceSelector::builder()
            .source(SourceClass::LlmDecision)
            .target(OverrideTarget::Kind {
                kind: FactKind::Comment,
            })
            .build();
        let disabled =
            done(operations.set_source_activation(selector, SourceActivation::Disabled, &person()))
                .sequence();
        let kept = operations.arbitration_policy().unwrap();

        for target in [replaced, disabled] {
            assert_entry_not_owned(operations.undo(Some(target), &agent()), target);
        }
        assert!(
            matches!(
                operations.undo(None, &agent()),
                Err(OperationError::NoOwnedEditToUndo)
            ),
            "{level}"
        );
        assert_eq!(operations.arbitration_policy().unwrap(), kept, "{level}");
    }
}

#[test]
fn a_conflict_review_of_a_human_is_never_reverted_by_an_agent() {
    for level in TrackingLevel::ALL {
        let workspace = Workspace::new();
        let operations = seeded(&workspace, level);
        let details = || {
            operations
                .conflict_details()
                .unwrap()
                .continue_value()
                .expect("conflict details completed")
        };
        let open = details().remove(0);
        let conflict = open.id();
        let revision = open.current().unwrap().revision();
        let acknowledged =
            done(operations.acknowledge_conflict(conflict, revision, &person())).sequence();
        let reviewed = listing_state(&details());
        assert_entry_not_owned(operations.undo(Some(acknowledged), &agent()), acknowledged);
        assert_eq!(listing_state(&details()), reviewed, "{level}");

        let current = details().remove(0);
        let claim = current.current().unwrap().evidence().claims()[0].id();
        let resolved = done(operations.resolve_conflict(
            conflict,
            current.current().unwrap().revision(),
            ConflictResolutionChoice::PickClaim { claim },
            &person(),
        ))
        .sequence();
        let settled = listing_state(&details());
        assert_entry_not_owned(operations.undo(Some(resolved), &agent()), resolved);
        assert_eq!(listing_state(&details()), settled, "{level}");
        assert_eq!(last(&operations), resolved, "{level}");
    }
}

#[test]
fn an_input_an_agent_loaded_is_its_own_where_the_level_records_the_origin() {
    for level in TrackingLevel::ALL {
        let workspace = Workspace::new();
        let operations =
            workspace.operations_with(OperationsConfig::builder().tracking_level(level).build());
        let (path, _input) = workspace.write_image("small.exe");
        operations
            .load_input(&path, &agent())
            .unwrap()
            .continue_value()
            .expect("input loading completed");
        let registered = last(&operations);

        if level == TrackingLevel::Minimal {
            // Neither the entry nor what it changes says who registered the input.
            assert_entry_not_owned(operations.undo(Some(registered), &agent()), registered);
            assert_eq!(operations.status().unwrap().inputs().len(), 1);
        } else {
            done(operations.undo(Some(registered), &agent()));
            assert_eq!(operations.status().unwrap().inputs().len(), 0);
        }
    }
}

#[test]
fn the_reduced_level_tells_the_human_from_the_agent_of_the_same_client() {
    let (_workspace, operations, input) = loaded(TrackingLevel::Reduced);
    let decided = rename(&operations, input, FIRST, "decided", &person()).sequence();
    let own = rename(&operations, input, SECOND, "guess", &agent()).sequence();

    assert_entry_not_owned(operations.undo(Some(decided), &agent()), decided);
    done(operations.undo(None, &agent()));
    done(operations.redo(None, &agent()));
    let rejected = done(operations.undo(Some(own), &person())).sequence();
    assert_revert_not_owned(operations.redo(Some(own), &agent()), own, rejected);
    assert_eq!(name_of(&operations, input, SECOND), None);
    assert_eq!(
        name_of(&operations, input, FIRST).as_deref(),
        Some("decided")
    );
}

#[test]
fn the_minimal_level_judges_an_edit_by_the_source_class_of_what_it_changes() {
    let (_workspace, operations, input) = loaded(TrackingLevel::Minimal);
    let decided = rename(&operations, input, FIRST, "decided", &person()).sequence();
    let own = rename(&operations, input, SECOND, "guess", &agent()).sequence();

    assert_entry_not_owned(operations.undo(Some(decided), &agent()), decided);
    let undone = done(operations.undo(None, &agent())).sequence();
    assert_eq!(name_of(&operations, input, SECOND), None);
    assert_eq!(
        name_of(&operations, input, FIRST).as_deref(),
        Some("decided")
    );

    // The source class of a claim does not say who reverted it, so the undo counts as a human's.
    assert_says(
        operations.redo(None, &agent()),
        &held("redo", own, undone, NOT_RECORDED),
    );
    assert_says(
        operations.redo(Some(own), &agent()),
        &kept(own, undone, NOT_RECORDED),
    );
    assert_revert_not_owned(operations.redo(Some(own), &agent()), own, undone);
    done(operations.redo(Some(own), &person()));
    assert_eq!(
        name_of(&operations, input, SECOND).as_deref(),
        Some("guess")
    );
}

#[test]
fn a_call_without_a_target_passes_over_what_the_caller_may_not_reverse() {
    let (_workspace, operations, input) = loaded(TrackingLevel::Complete);
    let first = rename(&operations, input, FIRST, "first", &agent());
    let second = rename(&operations, input, SECOND, "second", &agent()).sequence();
    done(operations.undo(Some(second), &person()));
    done(operations.redo(Some(second), &person()));

    let undone = done(operations.undo(None, &agent()));

    assert_eq!(undone.claim(), first.claim());
    assert_eq!(
        name_of(&operations, input, SECOND).as_deref(),
        Some("second")
    );
}

#[test]
fn an_agent_does_not_undo_a_load_while_claims_of_others_stand_on_the_input() {
    for level in [TrackingLevel::Complete, TrackingLevel::Reduced] {
        let (_workspace, operations, input, load) = loaded_by_the_agent(level);
        let decided = rename(&operations, input, FIRST, "decided", &person());
        let own = rename(&operations, input, SECOND, "guess", &agent());
        assert_eq!(done(operations.undo(None, &agent())).claim(), own.claim());
        let standing = last(&operations);

        assert_says(operations.undo(None, &agent()), &in_use(load, input, 1));
        assert_says(
            operations.undo(Some(load), &agent()),
            &in_use(load, input, 1),
        );

        assert_eq!(last(&operations), standing, "{level}");
        assert_eq!(inputs(&operations), 1, "{level}");
        assert_eq!(
            name_of(&operations, input, FIRST).as_deref(),
            Some("decided")
        );
        // Once nothing of another stands on the input, the load is the agent's to take back.
        let target = element(input, code_address() + FIRST);
        done(operations.retract_claim(target, decided.claim().unwrap(), &person()));
        done(operations.undo(None, &agent()));
        assert_eq!(inputs(&operations), 0, "{level}");
    }
}

#[test]
fn a_claim_of_another_agent_holds_the_load_and_a_human_undoes_it_all_the_same() {
    let (_workspace, operations, input, load) = loaded_by_the_agent(TrackingLevel::Complete);
    rename(
        &operations,
        input,
        FIRST,
        "theirs",
        &llm("other-client", "bob", "model-two"),
    );

    assert_says(
        operations.undo(Some(load), &agent()),
        &in_use(load, input, 1),
    );

    done(operations.undo(Some(load), &person()));
    assert_eq!(inputs(&operations), 0);
}

#[test]
fn a_load_that_others_rely_on_is_passed_over_for_the_next_edit_of_the_agent() {
    let (workspace, operations, input) = loaded(TrackingLevel::Complete);
    let own = rename(&operations, input, FIRST, "own", &agent());
    let (path, second) = workspace.write_image_with_code("second.exe", &[0xc3]);
    operations
        .load_input(&path, &agent())
        .unwrap()
        .continue_value()
        .expect("input loading completed");
    let load = last(&operations);
    rename(&operations, second, FIRST, "theirs", &person());

    let undone = done(operations.undo(None, &agent()));

    assert_eq!(undone.claim(), own.claim());
    assert_eq!(inputs(&operations), 2);
    assert_says(operations.undo(None, &agent()), &in_use(load, second, 1));
}
