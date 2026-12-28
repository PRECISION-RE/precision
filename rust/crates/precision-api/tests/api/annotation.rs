//! Names, comments, undo, redo and conflicts through the Connect codec.

use connectrpc::ErrorCode;
use precision_attribution::TrackingLevel;
use precision_contract::precision::annotation::v1::{
    CommentAddressRequest, ConflictCategory, ConflictStatus, GetAnnotationsRequest,
    ListConflictsRequest, PrimaryNameState, RedoRequest, RenameFunctionRequest, SourceClass,
    UndoRequest,
};
use precision_operations::OperationsConfig;

use crate::support::{Harness, code_of, code_reference, human, llm, reference};

fn rename(input: &str, name: &str) -> RenameFunctionRequest {
    RenameFunctionRequest {
        element: code_reference(input).into(),
        new_name: name.to_owned(),
        ..RenameFunctionRequest::default()
    }
}

fn annotations(input: &str) -> GetAnnotationsRequest {
    GetAnnotationsRequest {
        element: code_reference(input).into(),
        ..GetAnnotationsRequest::default()
    }
}

#[tokio::test]
async fn a_rename_through_the_api_names_the_element_and_returns_a_receipt() {
    let harness = Harness::new();
    let who = human("cli", "alice");
    let input = harness.load_small_image(&who).await;
    let client = harness.annotation(&who);

    let receipt = client
        .rename_function(rename(&input, "entry"))
        .await
        .unwrap()
        .into_owned()
        .receipt;
    let known = client
        .get_annotations(annotations(&input))
        .await
        .unwrap()
        .into_owned();

    assert_eq!(receipt.claim_id.len(), 64);
    assert!(receipt.sequence >= 2);
    assert_eq!(
        known.name_state.as_known(),
        Some(PrimaryNameState::PRIMARY_NAME_STATE_RESOLVED)
    );
    assert_eq!(known.primary.name, "entry");
    assert_eq!(
        known.primary.claims.as_slice(),
        std::slice::from_ref(&receipt.claim_id)
    );
}

#[tokio::test]
async fn an_element_nobody_named_has_an_absent_primary_name() {
    let harness = Harness::new();
    let who = human("cli", "alice");
    let input = harness.load_small_image(&who).await;

    let known = harness
        .annotation(&who)
        .get_annotations(annotations(&input))
        .await
        .unwrap()
        .into_owned();

    assert_eq!(
        known.name_state.as_known(),
        Some(PrimaryNameState::PRIMARY_NAME_STATE_ABSENT)
    );
    assert!(!known.primary.is_set());
    assert_eq!(known.comments.len(), 0);
}

#[tokio::test]
async fn a_comment_arrives_in_the_group_of_its_source_class() {
    let harness = Harness::new();
    let who = llm("mcp", "bob", "model-test");
    let input = harness.load_small_image(&human("cli", "alice")).await;
    let client = harness.annotation(&who);

    client
        .comment_address(CommentAddressRequest {
            element: code_reference(&input).into(),
            text: "looks like a prologue".to_owned(),
            ..CommentAddressRequest::default()
        })
        .await
        .unwrap();
    let known = client
        .get_annotations(annotations(&input))
        .await
        .unwrap()
        .into_owned();

    assert_eq!(known.comments.len(), 1);
    assert_eq!(
        known.comments[0].source_class.as_known(),
        Some(SourceClass::SOURCE_CLASS_LLM_DECISION)
    );
    assert_eq!(known.comments[0].entries[0].text, "looks like a prologue");
}

#[tokio::test]
async fn undo_and_redo_restore_the_name_and_return_the_claim() {
    let harness = Harness::new();
    let who = human("cli", "alice");
    let input = harness.load_small_image(&who).await;
    let client = harness.annotation(&who);
    let renamed = client
        .rename_function(rename(&input, "entry"))
        .await
        .unwrap()
        .into_owned()
        .receipt;

    let undone = client
        .undo(UndoRequest::default())
        .await
        .unwrap()
        .into_owned()
        .receipt;
    let after_undo = client
        .get_annotations(annotations(&input))
        .await
        .unwrap()
        .into_owned();
    let redone = client
        .redo(RedoRequest::default())
        .await
        .unwrap()
        .into_owned()
        .receipt;
    let after_redo = client
        .get_annotations(annotations(&input))
        .await
        .unwrap()
        .into_owned();

    assert_eq!(undone.claim_id, renamed.claim_id);
    assert_eq!(
        after_undo.name_state.as_known(),
        Some(PrimaryNameState::PRIMARY_NAME_STATE_ABSENT)
    );
    assert_eq!(redone.claim_id, renamed.claim_id);
    assert_eq!(after_redo.primary.name, "entry");
}

#[tokio::test]
async fn nothing_to_undo_and_nothing_to_redo_are_failed_preconditions() {
    let harness = Harness::new();
    let client = harness.annotation(&human("cli", "alice"));

    let undo = client.undo(UndoRequest::default()).await;
    let redo = client.redo(RedoRequest::default()).await;

    assert_eq!(code_of(undo), ErrorCode::FailedPrecondition);
    assert_eq!(code_of(redo), ErrorCode::FailedPrecondition);
}

#[tokio::test]
async fn an_entry_the_journal_does_not_hold_is_not_found() {
    let harness = Harness::new();

    let result = harness
        .annotation(&human("cli", "alice"))
        .undo(UndoRequest {
            sequence: Some(99),
            ..UndoRequest::default()
        })
        .await;

    assert_eq!(code_of(result), ErrorCode::NotFound);
}

#[tokio::test]
async fn two_authors_disagreeing_raise_a_conflict_the_api_lists_with_its_claims() {
    let harness = Harness::new();
    let input = harness.load_small_image(&human("cli", "alice")).await;
    let alice = harness
        .annotation(&human("cli", "alice"))
        .rename_function(rename(&input, "alice_name"))
        .await
        .unwrap()
        .into_owned()
        .receipt;
    let bob = harness
        .annotation(&human("mcp", "bob"))
        .rename_function(rename(&input, "bob_name"))
        .await
        .unwrap()
        .into_owned()
        .receipt;
    let client = harness.annotation(&human("cli", "alice"));

    let conflicts = client
        .list_conflicts(ListConflictsRequest {
            input: Some(input.clone()),
            ..ListConflictsRequest::default()
        })
        .await
        .unwrap()
        .into_owned()
        .conflicts;
    let known = client
        .get_annotations(annotations(&input))
        .await
        .unwrap()
        .into_owned();

    assert_eq!(conflicts.len(), 1);
    let conflict = &conflicts[0];
    assert_eq!(
        conflict.category.as_known(),
        Some(ConflictCategory::CONFLICT_CATEGORY_HUMAN_DECISIONS_DISAGREE)
    );
    assert_eq!(
        conflict.status.as_known(),
        Some(ConflictStatus::CONFLICT_STATUS_OPEN)
    );
    assert!(conflict.interrupts);
    assert_eq!(conflict.element.input, input);
    let mut claims = conflict.claims.clone();
    claims.sort();
    let mut expected = vec![alice.claim_id.clone(), bob.claim_id.clone()];
    expected.sort();
    assert_eq!(claims, expected);
    assert_eq!(
        known.name_state.as_known(),
        Some(PrimaryNameState::PRIMARY_NAME_STATE_UNRESOLVED)
    );
    assert_eq!(known.candidates.len(), 2);
}

#[tokio::test]
async fn the_conflicts_of_another_input_are_not_listed() {
    let harness = Harness::new();
    let input = harness.load_small_image(&human("cli", "alice")).await;
    for (client, author, name) in [("cli", "alice", "a"), ("mcp", "bob", "b")] {
        harness
            .annotation(&human(client, author))
            .rename_function(rename(&input, name))
            .await
            .unwrap();
    }

    let others = harness
        .annotation(&human("cli", "alice"))
        .list_conflicts(ListConflictsRequest {
            input: Some("0".repeat(64)),
            ..ListConflictsRequest::default()
        })
        .await
        .unwrap()
        .into_owned();

    assert_eq!(others.conflicts.len(), 0);
}

#[tokio::test]
async fn an_element_of_an_input_the_project_does_not_analyse_is_a_failed_precondition() {
    let harness = Harness::new();

    let result = harness
        .annotation(&human("cli", "alice"))
        .rename_function(RenameFunctionRequest {
            element: reference(&"0".repeat(64), 0x1000).into(),
            new_name: "name".to_owned(),
            ..RenameFunctionRequest::default()
        })
        .await;

    assert_eq!(code_of(result), ErrorCode::FailedPrecondition);
}

#[tokio::test]
async fn the_tracking_level_of_the_project_decides_what_the_claim_records() {
    let harness = Harness::with_config(
        OperationsConfig::builder()
            .tracking_level(TrackingLevel::Minimal)
            .build(),
    );
    let who = llm("mcp", "bob", "model-test");
    let input = harness.load_small_image(&who).await;
    harness
        .annotation(&who)
        .rename_function(rename(&input, "entry"))
        .await
        .unwrap();

    let entities = harness
        .api
        .operations()
        .project()
        .journal()
        .entities()
        .unwrap();

    let attribution: Vec<_> = entities
        .iter()
        .flat_map(precision_project_format::EntityFile::claims)
        .map(|claim| claim.content().attribution().entries().len())
        .collect();
    assert_eq!(attribution, [1]);
}
