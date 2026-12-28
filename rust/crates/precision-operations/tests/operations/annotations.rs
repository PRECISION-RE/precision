//! A rename and a comment are attributed claims; the tracking level changes what is recorded; claims of different
//! authors compete.

use precision_attribution::{AttributionField, TrackingLevel};
use precision_claims::{
    ClaimStatus, ConflictCategory, EffectiveValue, FactKey, FactKind, PrimaryName, SourceClass,
};
use precision_operations::{OperationError, OperationsConfig};

use crate::support::{TestOperations, Workspace, code_address, element, human, llm};

fn loaded(
    workspace: &Workspace,
    config: OperationsConfig,
) -> (TestOperations, precision_binary_model::InputIdentity) {
    let operations = workspace.operations_with(config);
    let (path, identity) = workspace.write_image("small.exe");
    operations
        .load_input(&path, &human("cli", "alice"))
        .unwrap()
        .continue_value()
        .expect("input loading must complete");
    (operations, identity)
}

fn primary_name(operations: &TestOperations, element: precision_claims::Element) -> Option<String> {
    let annotations = operations
        .annotations(element)
        .unwrap()
        .continue_value()
        .expect("annotation projection must complete");
    match annotations.name()?.value() {
        EffectiveValue::Name {
            primary: PrimaryName::Resolved { name },
            ..
        } => Some(name.name().as_str().to_owned()),
        _ => None,
    }
}

#[test]
fn a_rename_becomes_an_attributed_claim_that_names_the_element() {
    let workspace = Workspace::new();
    let (operations, identity) = loaded(&workspace, OperationsConfig::builder().build());
    let target = element(identity, code_address());

    let receipt = operations
        .rename_function(target, "entry_point", &human("cli", "alice"))
        .unwrap()
        .continue_value()
        .expect("rename must complete");

    assert_eq!(
        primary_name(&operations, target).as_deref(),
        Some("entry_point")
    );
    let file = operations.project().journal().entity(target).unwrap();
    let claim = file
        .claims()
        .iter()
        .find(|claim| Some(claim.id()) == receipt.claim())
        .unwrap();
    assert_eq!(claim.content().source(), SourceClass::HumanDecision);
    let entries: Vec<_> = claim
        .content()
        .attribution()
        .entries()
        .into_iter()
        .map(|entry| (entry.field(), entry.value().to_owned()))
        .collect();
    assert!(
        entries.contains(&(AttributionField::Client, "cli".to_owned())),
        "{entries:?}"
    );
    assert!(
        entries.contains(&(AttributionField::Author, "alice".to_owned())),
        "{entries:?}"
    );
}

#[test]
fn a_decision_of_a_language_model_is_recorded_with_its_declared_model() {
    let workspace = Workspace::new();
    let (operations, identity) = loaded(&workspace, OperationsConfig::builder().build());
    let target = element(identity, code_address());

    let receipt = operations
        .rename_function(target, "dispatch", &llm("mcp", "bob", "model-test"))
        .unwrap()
        .continue_value()
        .expect("rename must complete");

    let file = operations.project().journal().entity(target).unwrap();
    let claim = file
        .claims()
        .iter()
        .find(|claim| Some(claim.id()) == receipt.claim())
        .unwrap();
    assert_eq!(claim.content().source(), SourceClass::LlmDecision);
    let values: Vec<String> = claim
        .content()
        .attribution()
        .entries()
        .into_iter()
        .map(|entry| entry.value().to_owned())
        .collect();
    assert!(values.contains(&"model-test".to_owned()), "{values:?}");
    assert!(values.contains(&"llm".to_owned()), "{values:?}");
}

#[test]
fn each_tracking_level_records_what_it_keeps_and_nothing_more() {
    let record = llm("mcp", "bob", "model-test");
    let mut recorded = Vec::new();
    for level in [
        TrackingLevel::Complete,
        TrackingLevel::Reduced,
        TrackingLevel::Minimal,
    ] {
        let workspace = Workspace::new();
        let (operations, identity) = loaded(
            &workspace,
            OperationsConfig::builder().tracking_level(level).build(),
        );
        let target = element(identity, code_address());
        let receipt = operations
            .rename_function(target, "named", &record)
            .unwrap()
            .continue_value()
            .expect("rename must complete");
        let file = operations.project().journal().entity(target).unwrap();
        let claim = file
            .claims()
            .iter()
            .find(|claim| Some(claim.id()) == receipt.claim())
            .unwrap();
        recorded.push(
            claim
                .content()
                .attribution()
                .entries()
                .into_iter()
                .map(|entry| entry.field())
                .collect::<Vec<_>>(),
        );
    }

    let [complete, reduced, minimal] = &recorded[..] else {
        panic!("three levels");
    };
    assert_eq!(minimal, &[AttributionField::Client]);
    assert_eq!(
        reduced,
        &[AttributionField::Client, AttributionField::DecisionOrigin]
    );
    assert!(complete.contains(&AttributionField::Model));
    assert!(complete.contains(&AttributionField::Author));
    assert!(complete.len() > reduced.len());
}

#[test]
fn a_second_rename_by_the_same_author_replaces_the_first() {
    let workspace = Workspace::new();
    let (operations, identity) = loaded(&workspace, OperationsConfig::builder().build());
    let target = element(identity, code_address());
    let first = operations
        .rename_function(target, "first", &human("cli", "alice"))
        .unwrap()
        .continue_value()
        .expect("rename must complete");

    operations
        .rename_function(target, "second", &human("cli", "alice"))
        .unwrap()
        .continue_value()
        .expect("rename must complete");

    assert_eq!(primary_name(&operations, target).as_deref(), Some("second"));
    let file = operations.project().journal().entity(target).unwrap();
    let retracted = file
        .claims()
        .iter()
        .find(|claim| Some(claim.id()) == first.claim())
        .unwrap();
    assert_eq!(retracted.status(), ClaimStatus::Retracted);
}

#[test]
fn two_authors_naming_one_element_differently_leave_it_unresolved_with_a_conflict() {
    let workspace = Workspace::new();
    let (operations, identity) = loaded(&workspace, OperationsConfig::builder().build());
    let target = element(identity, code_address());
    operations
        .rename_function(target, "alice_name", &human("cli", "alice"))
        .unwrap()
        .continue_value()
        .expect("rename must complete");
    operations
        .rename_function(target, "bob_name", &human("mcp", "bob"))
        .unwrap()
        .continue_value()
        .expect("rename must complete");

    assert_eq!(primary_name(&operations, target), None);
    let conflicts = operations
        .conflicts(Some(identity))
        .unwrap()
        .continue_value()
        .expect("conflict projection must complete");
    assert_eq!(conflicts.len(), 1);
    let conflict = conflicts[0].conflict();
    assert_eq!(
        conflict.category(),
        ConflictCategory::HumanDecisionsDisagree
    );
    assert_eq!(
        conflict.fact(),
        FactKey::builder()
            .element(target)
            .kind(FactKind::Name)
            .build()
    );
    let others = operations
        .conflicts(Some(precision_binary_model::InputIdentity::of_content(
            b"other",
        )))
        .unwrap()
        .continue_value()
        .expect("conflict projection must complete");
    assert_eq!(others.len(), 0);
}

#[test]
fn comments_are_all_kept() {
    let workspace = Workspace::new();
    let (operations, identity) = loaded(&workspace, OperationsConfig::builder().build());
    let target = element(identity, code_address());

    operations
        .comment_address(target, "first thought", &human("cli", "alice"))
        .unwrap()
        .continue_value()
        .expect("comment must complete");
    operations
        .comment_address(target, "second thought", &human("cli", "alice"))
        .unwrap()
        .continue_value()
        .expect("comment must complete");

    let annotations = operations
        .annotations(target)
        .unwrap()
        .continue_value()
        .expect("annotation projection must complete");
    let Some(EffectiveValue::Comments { groups }) =
        annotations.comments().map(|fact| fact.value().clone())
    else {
        panic!("the comments must resolve");
    };
    let texts: Vec<&str> = groups
        .iter()
        .flat_map(precision_claims::CommentGroup::entries)
        .map(|entry| entry.text().as_str())
        .collect();
    assert_eq!(texts.len(), 2);
    assert!(texts.contains(&"first thought") && texts.contains(&"second thought"));
}

#[test]
fn an_element_of_an_input_the_project_does_not_analyse_is_refused() {
    let workspace = Workspace::new();
    let operations = workspace.operations();
    let stranger = precision_binary_model::InputIdentity::of_content(b"stranger");

    let error = operations
        .rename_function(element(stranger, 0x1000), "name", &human("cli", "alice"))
        .unwrap_err();

    assert!(
        matches!(error, OperationError::InputNotAnalysed { .. }),
        "{error:?}"
    );
}

#[test]
fn an_empty_name_and_an_empty_comment_are_refused() {
    let workspace = Workspace::new();
    let (operations, identity) = loaded(&workspace, OperationsConfig::builder().build());
    let target = element(identity, code_address());

    let name = operations
        .rename_function(target, "", &human("cli", "alice"))
        .unwrap_err();
    let comment = operations
        .comment_address(target, "", &human("cli", "alice"))
        .unwrap_err();

    assert!(matches!(name, OperationError::Text(_)), "{name:?}");
    assert!(matches!(comment, OperationError::Text(_)), "{comment:?}");
}

#[test]
fn address_operations_reject_independent_type_subjects_before_writing() {
    let workspace = Workspace::new();
    let operations = workspace.operations();
    let subject = precision_claims::Element::Type {
        type_id: "ab".repeat(32).parse().unwrap(),
    };
    let before = operations.status().unwrap();
    let who = human("cli", "alice");
    for error in [
        operations
            .rename_function(subject, "Node", &who)
            .unwrap_err(),
        operations
            .comment_address(subject, "definition", &who)
            .unwrap_err(),
    ] {
        assert!(matches!(error, OperationError::AddressRequired { element } if element == subject));
    }
    assert_eq!(operations.status().unwrap(), before);
}
