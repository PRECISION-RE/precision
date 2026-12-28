//! Catalogue write recovery and generation changes at the original revision.

use precision_journal::{
    AnalysisRevision, AppendRequest, FamilyGeneration, JournalError, ManifestEdit,
    PublicationOutcome, PublicationResources,
};

use crate::common::native_publication::{NativeFixture, native_fixture};
use crate::common::{Project, person, status_evidence};

#[cfg(feature = "fault-injection")]
mod power_cut;

/// The state a recovered journal reports: the catalogue it holds and the figures the admission judges it by.
///
/// The incarnation is left out: a transition that seals the selected family issues a fresh one, which differs from
/// one run to the next.
fn state(project: &Project) -> String {
    let text = format!(
        "{:?} {:?}",
        status_evidence(&project.journal),
        project
            .journal
            .catalog_usage()
            .unwrap()
            .continue_value()
            .expect("catalogue usage must complete")
    );
    let marker = "incarnation: InputIdentity(";
    let mut masked = String::new();
    let mut rest = text.as_str();
    while let Some(start) = rest.find(marker) {
        let (head, tail) = rest.split_at(start + marker.len());
        masked.push_str(head);
        rest = tail.split_once(')').map_or("", |(_, remainder)| remainder);
        masked.push_str("..)");
    }
    masked.push_str(rest);
    masked
}

/// The revision a writer reads before it writes, which is the token of its write.
fn token(project: &Project) -> AnalysisRevision {
    project
        .journal
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot must complete")
        .revision()
}

/// Publishes `fixture` at `expected`; `Ok(true)` when the journal answers that the view moved.
fn publish_at(
    project: &Project,
    fixture: &NativeFixture,
    expected: AnalysisRevision,
) -> Result<bool, JournalError> {
    let std::ops::ControlFlow::Continue(snapshot) = project.journal.arbitration_snapshot()? else {
        panic!("snapshot stopped");
    };
    let capability = project
        .journal
        .register_native_producer(fixture.recipe.clone())?;
    project
        .journal
        .publish_namespace_fixture(
            &capability,
            expected,
            fixture.claims.clone(),
            fixture.certificate(&snapshot, &[])?,
            fixture.qualification.clone(),
            &PublicationResources::builder()
                .producer(&fixture.run)
                .build(),
        )
        .map(|outcome| match outcome {
            std::ops::ControlFlow::Continue(outcome) => {
                matches!(outcome, PublicationOutcome::Stale { .. })
            }
            std::ops::ControlFlow::Break(()) => panic!("publication stopped"),
        })
}

fn publish(project: &Project, fixture: &NativeFixture) -> Result<(), JournalError> {
    publish_at(project, fixture, token(project)).map(drop)
}

/// Moves the view of the project without touching the families: a manifest input is added.
fn move_the_view(project: &Project) {
    project
        .journal
        .append(
            &AppendRequest::builder()
                .attribution(person())
                .edits(Vec::new())
                .manifest_edits(vec![ManifestEdit::add_input(
                    precision_binary_model::InputIdentity::of_content(b"another input"),
                )])
                .build(),
        )
        .unwrap()
        .continue_value()
        .expect("append must complete");
}

#[test]
fn an_advance_with_seals_at_a_stale_revision_is_refused_as_a_moved_view_and_changes_nothing() {
    let project = Project::new();
    publish(&project, &native_fixture(&[0xc3])).unwrap();
    let stale = token(&project);
    move_the_view(&project);
    let before = state(&project);

    let refused = project
        .journal
        .advance_family_generation(stale, &[FamilyGeneration::FIRST]);

    assert!(
        matches!(refused, Err(JournalError::FamilyGenerationViewChanged(_))),
        "the stale token is the refusal, not FamilyAlreadySealed or a write: {:?}",
        refused.map(|_| ())
    );
    assert_eq!(state(&project), before, "nothing was staged");
}

#[test]
fn a_write_between_reopen_and_recovery_mints_no_second_generation() {
    let project = Project::new();
    publish(&project, &native_fixture(&[0xc3])).unwrap();
    let pre_write = token(&project);
    project
        .journal
        .advance_family_generation(pre_write, &[])
        .unwrap()
        .continue_value()
        .expect("generation advance must complete");
    move_the_view(&project);
    let opened = state(&project);

    let retried = project.journal.advance_family_generation(pre_write, &[]);

    assert!(
        matches!(retried, Err(JournalError::FamilyGenerationViewChanged(_))),
        "{:?}",
        retried.map(|_| ())
    );
    assert_eq!(state(&project), opened, "one generation was opened, once");
}

#[test]
fn a_stale_token_naming_an_already_sealed_family_is_the_moved_view_never_the_seal_refusal() {
    let project = Project::new();
    publish(&project, &native_fixture(&[0xc3])).unwrap();
    let stale = token(&project);
    project
        .journal
        .advance_family_generation(stale, &[FamilyGeneration::FIRST])
        .unwrap()
        .continue_value()
        .expect("generation advance must complete");
    let before = state(&project);

    let retried = project
        .journal
        .advance_family_generation(stale, &[FamilyGeneration::FIRST]);

    assert!(
        matches!(retried, Err(JournalError::FamilyGenerationViewChanged(_))),
        "the blind retry would be refused as an already sealed family: {:?}",
        retried.map(|_| ())
    );
    assert_eq!(state(&project), before);
}
