//! A project holds several inputs: their facts stay apart in the resolution, in the tree and in git.

use precision_claims::{ClaimStanding, FactKey, FactKind, SourceClass};
use precision_project::CheckpointReason;

use crate::common::{
    Workspace, analyse, append_claim, attribution, element, element_of, expect_completed, input,
    name_claim, name_claim_for, name_claim_on, other_input, primary_name_of,
};

#[test]
fn independent_type_entities_resolve_and_checkpoint_without_a_loaded_binary() {
    use precision_claims::Element;
    let workspace = Workspace::new();
    let (project, _) = workspace.open();
    let who = attribution("cli", "operator");
    let subject = Element::Type {
        type_id: "ab".repeat(32).parse().unwrap(),
    };
    let claim = name_claim_for(subject, "Node", SourceClass::HumanDecision);
    append_claim(&project, &claim, &who);
    assert_eq!(project.manifest().unwrap().inputs(), []);
    assert_eq!(primary_name_of(&project, subject).as_deref(), Some("Node"));
    project
        .checkpoint_all(CheckpointReason::ExplicitSave)
        .unwrap();
    assert!(
        workspace
            .git_output(&["ls-tree", "-r", "--name-only", "HEAD"])
            .contains(&format!(
                "precision/types/{}.jsonl",
                subject.type_id().unwrap()
            ))
    );
    workspace.assert_sound_and_clean();
    drop(project);
    let (reopened, _) = workspace.open();
    assert_eq!(reopened.manifest().unwrap().inputs(), []);
    assert_eq!(primary_name_of(&reopened, subject).as_deref(), Some("Node"));
    assert_eq!(
        reopened.journal().entity(subject).unwrap().claims(),
        [claim]
    );
    workspace.assert_sound_and_clean();
}

#[test]
fn the_same_address_of_two_inputs_resolves_to_the_facts_of_each() {
    let workspace = Workspace::new();
    let (project, _) = workspace.open();
    let who = attribution("cli", "operator");
    analyse(&project, &who);
    expect_completed(project.add_input(other_input(), who.clone()).unwrap());

    append_claim(
        &project,
        &name_claim(0x1000, "here", SourceClass::DebugInformation),
        &who,
    );
    append_claim(
        &project,
        &name_claim_on(
            other_input(),
            0x1000,
            "there",
            SourceClass::DebugInformation,
        ),
        &who,
    );

    assert_eq!(
        primary_name_of(&project, element(0x1000)).as_deref(),
        Some("here")
    );
    assert_eq!(
        primary_name_of(&project, element_of(other_input(), 0x1000)).as_deref(),
        Some("there")
    );
    assert_eq!(
        expect_completed(project.resolution().unwrap()).conflicts(),
        []
    );
    assert_ne!(
        workspace.file_of(0x1000),
        workspace.file_of_element(element_of(other_input(), 0x1000))
    );
}

#[test]
fn the_inputs_of_a_project_are_kept_when_it_opens_again() {
    let workspace = Workspace::new();
    let (project, _) = workspace.open();
    let who = attribution("cli", "operator");
    analyse(&project, &who);
    expect_completed(project.add_input(other_input(), who).unwrap());
    drop(project);

    let (reopened, _) = workspace.open();

    let mut expected = vec![input(), other_input()];
    expected.sort();
    assert_eq!(reopened.manifest().unwrap().inputs(), expected);
}

#[test]
fn both_inputs_are_committed_and_git_finds_the_repository_sound() {
    let workspace = Workspace::new();
    let (project, _) = workspace.open();
    let who = attribution("cli", "operator");
    analyse(&project, &who);
    expect_completed(project.add_input(other_input(), who.clone()).unwrap());
    append_claim(
        &project,
        &name_claim(0x1000, "here", SourceClass::DebugInformation),
        &who,
    );
    append_claim(
        &project,
        &name_claim_on(
            other_input(),
            0x1000,
            "there",
            SourceClass::DebugInformation,
        ),
        &who,
    );

    project
        .checkpoint_all(CheckpointReason::ExplicitSave)
        .unwrap();

    let files = workspace.git_output(&["ls-tree", "-r", "--name-only", "HEAD"]);
    assert!(files.contains(&format!("precision/entities/{}/", input())));
    assert!(files.contains(&format!("precision/entities/{}/", other_input())));
    workspace.assert_sound_and_clean();
}

#[test]
fn a_claim_about_an_input_the_project_does_not_analyse_is_kept_and_takes_no_part() {
    let workspace = Workspace::new();
    let (project, _) = workspace.open();
    let who = attribution("cli", "operator");
    analyse(&project, &who);
    let stranger = name_claim_on(other_input(), 0x1000, "there", SourceClass::HumanDecision);
    append_claim(&project, &stranger, &who);

    let resolution = expect_completed(project.resolution().unwrap());

    let slot = FactKey::builder()
        .element(element_of(other_input(), 0x1000))
        .kind(FactKind::Name)
        .build();
    assert_eq!(
        resolution
            .fact(&slot)
            .unwrap()
            .standings()
            .get(&stranger.id()),
        Some(&ClaimStanding::Inapplicable)
    );
    assert!(
        workspace
            .file_of_element(element_of(other_input(), 0x1000))
            .is_file()
    );
}
