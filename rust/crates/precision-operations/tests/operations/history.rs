//! Undo and redo are attributed entries that revert an edit and revert a revert.

use precision_claims::{EffectiveValue, PrimaryName};
use precision_journal::Sequence;
use precision_operations::OperationError;

use crate::support::{TestOperations, Workspace, code_address, element, human};

fn name_of(operations: &TestOperations, target: precision_claims::Element) -> Option<String> {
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

/// Operations with a loaded input and one rename, with the element and the receipt of the rename.
fn renamed() -> (
    Workspace,
    TestOperations,
    precision_claims::Element,
    precision_operations::ChangeReceipt,
) {
    let workspace = Workspace::new();
    let operations = workspace.operations();
    let (path, identity) = workspace.write_image("small.exe");
    operations
        .load_input(&path, &human("cli", "alice"))
        .unwrap()
        .continue_value()
        .expect("input loading completed");
    let target = element(identity, code_address());
    let receipt = operations
        .rename_function(target, "renamed", &human("cli", "alice"))
        .unwrap()
        .continue_value()
        .expect("rename completed");
    (workspace, operations, target, receipt)
}

#[test]
fn undo_without_a_target_reverts_the_latest_edit_and_names_its_claim() {
    let (_workspace, operations, target, rename) = renamed();

    let undo = operations
        .undo(None, &human("cli", "alice"))
        .unwrap()
        .continue_value()
        .expect("undo completed");

    assert_eq!(name_of(&operations, target), None);
    assert_eq!(undo.claim(), rename.claim());
    assert!(undo.sequence() > rename.sequence());
}

#[test]
fn redo_without_a_target_restores_the_change_that_was_undone() {
    let (_workspace, operations, target, rename) = renamed();
    operations
        .undo(None, &human("cli", "alice"))
        .unwrap()
        .continue_value()
        .expect("undo completed");

    let redo = operations
        .redo(None, &human("cli", "alice"))
        .unwrap()
        .continue_value()
        .expect("redo completed");

    assert_eq!(name_of(&operations, target).as_deref(), Some("renamed"));
    assert_eq!(redo.claim(), rename.claim());
}

#[test]
fn an_explicit_entry_is_undone_and_then_redone_by_its_number() {
    let (_workspace, operations, target, rename) = renamed();

    operations
        .undo(Some(rename.sequence()), &human("cli", "alice"))
        .unwrap()
        .continue_value()
        .expect("undo completed");
    assert_eq!(name_of(&operations, target), None);
    operations
        .redo(Some(rename.sequence()), &human("cli", "alice"))
        .unwrap()
        .continue_value()
        .expect("redo completed");

    assert_eq!(name_of(&operations, target).as_deref(), Some("renamed"));
}

#[test]
fn repeated_original_edit_cycles_survive_restart_without_reverting_input_registration() {
    for explicit in [false, true] {
        let (workspace, mut operations, target, rename) = renamed();
        let who = human("cli", "alice");
        let original = operations
            .project()
            .journal()
            .entry(rename.sequence())
            .unwrap()
            .unwrap();
        for _ in 0..4 {
            let selected = explicit.then_some(rename.sequence());
            let undo = operations
                .undo(selected, &who)
                .unwrap()
                .continue_value()
                .expect("undo completed");
            assert_eq!(undo.claim(), rename.claim());
            assert_eq!(name_of(&operations, target), None);
            assert_eq!(operations.status().unwrap().inputs().len(), 1);
            operations.end_session().unwrap();
            drop(operations);
            operations = workspace.operations();
            let redo = operations
                .redo(selected, &who)
                .unwrap()
                .continue_value()
                .expect("redo completed");
            assert_eq!(redo.claim(), rename.claim());
            assert_eq!(name_of(&operations, target).as_deref(), Some("renamed"));
            assert!(matches!(
                operations.redo(None, &who),
                Err(OperationError::NothingToRedo)
            ));
            assert!(
                matches!(operations.redo(Some(rename.sequence()), &who), Err(OperationError::NotRedoable { sequence }) if sequence == rename.sequence())
            );
            assert_eq!(
                operations
                    .project()
                    .journal()
                    .entry(rename.sequence())
                    .unwrap()
                    .unwrap(),
                original
            );
            operations.end_session().unwrap();
            drop(operations);
            operations = workspace.operations();
            assert_eq!(operations.status().unwrap().inputs().len(), 1);
        }
    }
}

#[test]
fn multiple_active_edits_keep_original_targets_and_real_postimage_conflicts() {
    let (_workspace, operations, target, first) = renamed();
    let who = human("cli", "alice");
    let second_target = element(target.input().unwrap(), code_address() + 1);
    let second = operations
        .rename_function(second_target, "second", &who)
        .unwrap()
        .continue_value()
        .expect("rename completed");
    operations
        .undo(Some(first.sequence()), &who)
        .unwrap()
        .continue_value()
        .expect("undo completed");
    assert_eq!(
        name_of(&operations, second_target).as_deref(),
        Some("second")
    );
    operations
        .redo(Some(first.sequence()), &who)
        .unwrap()
        .continue_value()
        .expect("redo completed");
    let undo = operations
        .undo(None, &who)
        .unwrap()
        .continue_value()
        .expect("undo completed");
    assert_eq!(undo.claim(), second.claim());
    assert_eq!(name_of(&operations, target).as_deref(), Some("renamed"));
    operations
        .redo(None, &who)
        .unwrap()
        .continue_value()
        .expect("redo completed");
    operations
        .rename_function(target, "changed", &who)
        .unwrap()
        .continue_value()
        .expect("rename completed");
    let sequence = operations.project().journal().last_sequence().unwrap();
    let error = operations.undo(Some(first.sequence()), &who).unwrap_err();
    assert!(matches!(
        error,
        OperationError::Project(cause) if matches!(*cause,
            precision_project::ProjectError::Journal(precision_journal::JournalError::RevertConflict { .. }))
    ));
    assert_eq!(
        operations.project().journal().last_sequence().unwrap(),
        sequence
    );
    assert_eq!(name_of(&operations, target).as_deref(), Some("changed"));
    assert_eq!(operations.status().unwrap().inputs().len(), 1);
}

#[test]
fn undo_and_redo_are_attributed_to_whoever_asks() {
    let (_workspace, operations, _target, _rename) = renamed();

    let undo = operations
        .undo(None, &human("mcp", "bob"))
        .unwrap()
        .continue_value()
        .expect("undo completed");

    let entry = operations
        .project()
        .journal()
        .entry(undo.sequence())
        .unwrap()
        .unwrap();
    assert_eq!(entry.attribution().client().as_str(), "mcp");
}

#[test]
fn when_everything_is_undone_there_is_nothing_more_to_undo_and_the_input_registration_is_an_edit_too()
 {
    let (_workspace, operations, _target, _rename) = renamed();

    operations
        .undo(None, &human("cli", "alice"))
        .unwrap()
        .continue_value()
        .expect("undo completed");
    // The registration of the input is the earlier edit.
    operations
        .undo(None, &human("cli", "alice"))
        .unwrap()
        .continue_value()
        .expect("undo completed");
    let error = operations.undo(None, &human("cli", "alice")).unwrap_err();

    assert!(matches!(error, OperationError::NothingToUndo), "{error:?}");
}

#[test]
fn nothing_to_redo_before_any_undo() {
    let (_workspace, operations, _target, _rename) = renamed();

    let error = operations.redo(None, &human("cli", "alice")).unwrap_err();

    assert!(matches!(error, OperationError::NothingToRedo), "{error:?}");
}

#[test]
fn an_entry_undone_already_cannot_be_undone_again() {
    let (_workspace, operations, _target, rename) = renamed();
    operations
        .undo(Some(rename.sequence()), &human("cli", "alice"))
        .unwrap()
        .continue_value()
        .expect("undo completed");

    let error = operations
        .undo(Some(rename.sequence()), &human("cli", "alice"))
        .unwrap_err();

    assert!(
        matches!(error, OperationError::AlreadyUndone { .. }),
        "{error:?}"
    );
}

#[test]
fn a_revert_is_not_undone_as_an_edit_and_an_edit_that_was_not_undone_is_not_redone() {
    let (_workspace, operations, _target, rename) = renamed();
    let undo = operations
        .undo(Some(rename.sequence()), &human("cli", "alice"))
        .unwrap()
        .continue_value()
        .expect("undo completed");

    let not_undoable = operations
        .undo(Some(undo.sequence()), &human("cli", "alice"))
        .unwrap_err();
    let not_redoable = operations
        .redo(Some(Sequence::new(1)), &human("cli", "alice"))
        .unwrap_err();

    assert!(
        matches!(not_undoable, OperationError::NotUndoable { .. }),
        "{not_undoable:?}"
    );
    assert!(
        matches!(not_redoable, OperationError::NotRedoable { .. }),
        "{not_redoable:?}"
    );
}

#[test]
fn an_entry_the_journal_does_not_hold_is_a_typed_journal_error() {
    let (_workspace, operations, _target, _rename) = renamed();

    let error = operations
        .undo(Some(Sequence::new(99)), &human("cli", "alice"))
        .unwrap_err();

    assert!(matches!(error, OperationError::Journal(_)), "{error:?}");
}
