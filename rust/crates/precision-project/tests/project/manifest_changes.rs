//! A change of the policy or of the inputs is an attributed, undoable change like any other, committed under its own
//! attribution tuple.

use precision_claims::SourceClass;
use precision_journal::{OperationKind, Sequence};
use precision_project::CheckpointReason;
use precision_project_format::ProjectFile;
use precision_version_control::VersionControl;

use crate::common::{
    Workspace, append_claim, attribution, expect_completed, heuristics_first, input, name_claim,
    other_input,
};

fn manifest_on_disk(workspace: &Workspace) -> Vec<u8> {
    std::fs::read(workspace.root().join(ProjectFile::manifest_path())).unwrap()
}

fn committed_manifest(workspace: &Workspace) -> Vec<u8> {
    workspace
        .git(&["show", &format!("HEAD:{}", ProjectFile::manifest_path())])
        .stdout
}

#[test]
fn a_change_of_the_policy_is_an_entry_attributed_to_whoever_made_it() {
    let workspace = Workspace::new();
    let (project, _) = workspace.open();
    let bob = attribution("mcp", "bob");

    let outcome = expect_completed(project.set_policy(heuristics_first(), bob.clone()).unwrap());

    assert_eq!(outcome.sequence(), Some(Sequence::new(1)));
    let entry = project.journal().entry(Sequence::new(1)).unwrap().unwrap();
    assert_eq!(entry.attribution(), &bob);
    assert_eq!(entry.operation(), OperationKind::Edit);
    assert_eq!(
        entry.manifest().unwrap().after().policy(),
        &heuristics_first()
    );
    assert_eq!(
        manifest_on_disk(&workspace),
        project.manifest().unwrap().to_bytes().unwrap()
    );
}

#[test]
fn a_checkpoint_never_mixes_a_change_of_the_manifest_with_the_claims_of_another_tuple() {
    let workspace = Workspace::new();
    let (project, _) = workspace.open();
    let alice = attribution("cli", "alice");
    let bob = attribution("mcp", "bob");
    append_claim(
        &project,
        &name_claim(0x1000, "main", SourceClass::HumanDecision),
        &alice,
    );
    expect_completed(project.set_policy(heuristics_first(), bob).unwrap());

    let recorded = project
        .checkpoint_all(CheckpointReason::ExplicitSave)
        .unwrap()
        .into_recorded();

    assert_eq!(recorded.len(), 2);
    let history = project.version_control().history(10).unwrap();
    assert_eq!(history[0].trailers().client(), Some("mcp"));
    assert_eq!(history[1].trailers().client(), Some("cli"));
    let first_commit = workspace
        .git_output(&["rev-list", "--max-parents=0", "HEAD"])
        .trim()
        .to_owned();
    let default_manifest = workspace
        .git(&[
            "show",
            &format!("{first_commit}:{}", ProjectFile::manifest_path()),
        ])
        .stdout;
    assert_ne!(default_manifest, committed_manifest(&workspace));
    assert_eq!(
        committed_manifest(&workspace),
        project.manifest().unwrap().to_bytes().unwrap()
    );
    workspace.assert_sound_and_clean();
}

#[test]
fn a_change_of_the_inputs_is_undone_like_any_other_change() {
    let workspace = Workspace::new();
    let (project, _) = workspace.open();
    let who = attribution("cli", "operator");
    expect_completed(project.add_input(input(), who.clone()).unwrap());
    expect_completed(project.add_input(other_input(), who.clone()).unwrap());

    expect_completed(project.revert(Sequence::new(2), who).unwrap());

    assert_eq!(project.manifest().unwrap().inputs(), [input()]);
    assert_eq!(
        manifest_on_disk(&workspace),
        project.manifest().unwrap().to_bytes().unwrap()
    );
}

#[test]
fn the_manifest_after_a_change_survives_a_restart() {
    let workspace = Workspace::new();
    let (project, _) = workspace.open();
    let who = attribution("cli", "operator");
    expect_completed(project.set_policy(heuristics_first(), who.clone()).unwrap());
    expect_completed(project.add_input(input(), who).unwrap());
    drop(project);

    let (reopened, report) = workspace.open();

    assert_eq!(report.recovery().replayed(), []);
    let manifest = reopened.manifest().unwrap();
    assert_eq!(manifest.policy(), &heuristics_first());
    assert_eq!(manifest.inputs(), [input()]);
}

#[test]
fn source_activation_checkpoints_and_restarts_preserve_deciders_and_unrelated_assertions() {
    use precision_claims::{SourceActivation, SourceActivationOverride, SourceSelector};
    use precision_journal::AppendOutcome;
    let workspace = Workspace::new();
    let (project, _) = workspace.open();
    let alice = attribution("cli", "alice");
    let bob = attribution("mcp", "bob");
    let claim = name_claim(0x1000, "retained", SourceClass::HumanDecision);
    append_claim(&project, &claim, &alice);
    let before = project.manifest().unwrap();
    let entry = SourceActivationOverride::builder()
        .selector(
            SourceSelector::builder()
                .source(SourceClass::ForeignImport)
                .build(),
        )
        .activation(SourceActivation::Disabled)
        .decided_by(bob.clone())
        .build();
    assert_eq!(
        expect_completed(
            project
                .override_source_activation(entry.clone(), bob.clone())
                .unwrap()
        )
        .sequence(),
        Some(Sequence::new(2))
    );
    let after = project.manifest().unwrap();
    assert_eq!(
        after.policy().source_overrides(),
        std::slice::from_ref(&entry)
    );
    assert_eq!(
        expect_completed(
            project
                .override_source_activation(entry.clone(), bob.clone())
                .unwrap()
        ),
        AppendOutcome::Unchanged
    );
    assert_eq!(project.journal().last_sequence().unwrap(), Sequence::new(2));
    assert_eq!(
        project
            .checkpoint_all(CheckpointReason::ExplicitSave)
            .unwrap()
            .into_recorded()
            .len(),
        2
    );
    let history = project.version_control().history(10).unwrap();
    assert_eq!(history[0].trailers().client(), Some("mcp"));
    assert_eq!(history[1].trailers().client(), Some("cli"));
    assert_eq!(committed_manifest(&workspace), after.to_bytes().unwrap());
    expect_completed(project.revert(Sequence::new(2), alice.clone()).unwrap());
    assert_eq!(project.manifest().unwrap(), before);
    expect_completed(project.revert(Sequence::new(3), alice).unwrap());
    assert_eq!(project.manifest().unwrap(), after);
    assert_eq!(
        project
            .journal()
            .entity(claim.content().element())
            .unwrap()
            .claims(),
        std::slice::from_ref(&claim)
    );
    drop(project);
    let (reopened, report) = workspace.open();
    assert_eq!(report.recovery().replayed(), []);
    assert_eq!(reopened.manifest().unwrap(), after);
    assert_eq!(manifest_on_disk(&workspace), after.to_bytes().unwrap());
    assert_eq!(
        reopened
            .journal()
            .entity(claim.content().element())
            .unwrap()
            .claims(),
        std::slice::from_ref(&claim)
    );
    assert_eq!(
        reopened.manifest().unwrap().policy().source_overrides()[0].decided_by(),
        &bob
    );
    workspace.assert_sound_and_clean();
}
