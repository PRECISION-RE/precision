//! The manifest is a file of the journal like the entity files: an attributed entry, undone and recovered like any.

use precision_attribution::TrackingLevel;
use precision_claims::{
    Combiner, FactKind, KindPolicy, OverrideTarget, Policy, PolicyOverride, RankEntry, SourceClass,
};
use precision_journal::{AppendOutcome, JournalError, ManifestEdit, OperationKind, Sequence};
use precision_project_format::{ProjectFile, ProjectManifest, TreeReader, replace_file};
use precision_resource_bounds::ResourceBounds;

use crate::common::{
    Project, assert_request, attribution, input, manifest_bytes, manifest_request, name_claim,
    other_input, person,
};

fn heuristics_first() -> Policy {
    Policy::builder()
        .names(
            KindPolicy::builder()
                .combiner(Combiner::PrimaryWithAliases)
                .ranking(vec![RankEntry::any(SourceClass::AnalysisHeuristic)])
                .build(),
        )
        .comments(Policy::default().base(FactKind::Comment).clone())
        .build()
        .unwrap()
}

#[test]
fn concurrent_policy_overrides_keep_every_unrelated_target_and_decider() {
    let project = Project::new();
    std::thread::scope(|threads| {
        for kind in FactKind::ALL {
            let journal = &project.journal;
            threads.spawn(move || {
                let who = attribution(TrackingLevel::Complete, "cli", &kind.to_string());
                let entry = PolicyOverride::builder()
                    .target(OverrideTarget::Kind { kind })
                    .policy(
                        KindPolicy::builder()
                            .combiner(Policy::default().base(kind).combiner())
                            .ranking(Vec::new())
                            .build(),
                    )
                    .decided_by(who.clone())
                    .build();
                journal
                    .append(&manifest_request(
                        who,
                        vec![ManifestEdit::override_policy(entry)],
                    ))
                    .unwrap()
                    .continue_value()
                    .expect("append completed");
            });
        }
    });
    let manifest = project.journal.manifest().unwrap();
    assert_eq!(manifest.policy().overrides().len(), FactKind::ALL.len());
    for kind in FactKind::ALL {
        let entry = manifest
            .policy()
            .overrides()
            .iter()
            .find(|entry| entry.target() == &OverrideTarget::Kind { kind })
            .unwrap();
        assert_eq!(
            entry.decided_by(),
            &attribution(TrackingLevel::Complete, "cli", &kind.to_string())
        );
        assert_eq!(entry.policy().ranking(), []);
        assert_eq!(
            project
                .journal
                .append(&manifest_request(
                    entry.decided_by().clone(),
                    vec![ManifestEdit::override_policy(entry.clone())]
                ))
                .unwrap()
                .continue_value()
                .expect("append completed"),
            AppendOutcome::Unchanged
        );
    }
    let project = project.reopened();
    assert_eq!(project.journal.manifest().unwrap(), manifest);
    assert_eq!(manifest_bytes(&project), Some(manifest.to_bytes().unwrap()));
}

#[test]
fn an_incompatible_override_refuses_the_complete_transaction_without_mutation() {
    let project = Project::new();
    let before = project.journal.manifest().unwrap();
    let sequence = project.journal.last_sequence().unwrap();
    let entry = PolicyOverride::builder()
        .target(OverrideTarget::Kind {
            kind: FactKind::Comment,
        })
        .policy(
            KindPolicy::builder()
                .combiner(Combiner::PickOne)
                .ranking(Vec::new())
                .build(),
        )
        .decided_by(person())
        .build();
    let error = project
        .journal
        .append(&manifest_request(
            person(),
            vec![
                ManifestEdit::add_input(input()),
                ManifestEdit::override_policy(entry),
            ],
        ))
        .unwrap_err();
    assert!(matches!(
        error,
        JournalError::Policy(precision_claims::PolicyError::CombinerMismatch {
            kind: FactKind::Comment,
            combiner: Combiner::PickOne,
        })
    ));
    assert_eq!(project.journal.manifest().unwrap(), before);
    assert_eq!(project.journal.last_sequence().unwrap(), sequence);
    assert_eq!(manifest_bytes(&project), Some(before.to_bytes().unwrap()));
}

#[test]
fn a_new_project_holds_the_default_manifest() {
    let project = Project::new();

    assert_eq!(
        project.journal.manifest().unwrap(),
        ProjectManifest::builder().build()
    );
}

#[test]
fn a_change_of_the_policy_is_an_attributed_entry_that_reaches_the_index_and_the_tree() {
    let project = Project::new();
    let who = attribution(TrackingLevel::Complete, "cli", "operator");

    let outcome = project
        .journal
        .append(&manifest_request(
            who.clone(),
            vec![ManifestEdit::set_policy(heuristics_first())],
        ))
        .unwrap()
        .continue_value()
        .expect("append completed");

    assert_eq!(
        outcome,
        AppendOutcome::Committed {
            sequence: Sequence::new(1)
        }
    );
    let entry = project.journal.entry(Sequence::new(1)).unwrap().unwrap();
    assert_eq!(entry.attribution(), &who);
    assert_eq!(entry.operation(), OperationKind::Edit);
    assert_eq!(entry.changes().len(), 0);
    let change = entry.manifest().expect("the entry changes the manifest");
    assert_eq!(change.before(), &ProjectManifest::builder().build());
    assert_eq!(change.after().policy(), &heuristics_first());
    let current = project.journal.manifest().unwrap();
    assert_eq!(current.policy(), &heuristics_first());
    assert_eq!(manifest_bytes(&project), Some(current.to_bytes().unwrap()));
    assert_eq!(
        project.journal.materialized_through().unwrap(),
        Sequence::new(1)
    );
}

#[test]
fn a_change_of_the_inputs_is_an_entry_and_an_input_already_there_changes_nothing() {
    let project = Project::new();

    project
        .journal
        .append(&manifest_request(
            person(),
            vec![ManifestEdit::add_input(input())],
        ))
        .unwrap()
        .continue_value()
        .expect("append completed");
    let again = project
        .journal
        .append(&manifest_request(
            person(),
            vec![ManifestEdit::add_input(input())],
        ))
        .unwrap()
        .continue_value()
        .expect("append completed");

    assert_eq!(again, AppendOutcome::Unchanged);
    assert_eq!(project.journal.manifest().unwrap().inputs(), [input()]);
    assert_eq!(project.journal.last_sequence().unwrap(), Sequence::new(1));
}

#[test]
fn one_entry_may_change_claims_and_the_manifest_together() {
    let project = Project::new();
    let claim = name_claim(0x1000, "main", SourceClass::HumanDecision);
    let request = precision_journal::AppendRequest::builder()
        .attribution(person())
        .edits(vec![crate::common::assert_edit(&claim)])
        .manifest_edits(vec![
            ManifestEdit::add_input(input()),
            ManifestEdit::add_input(other_input()),
        ])
        .build();

    project
        .journal
        .append(&request)
        .unwrap()
        .continue_value()
        .expect("append completed");

    let entry = project.journal.entry(Sequence::new(1)).unwrap().unwrap();
    assert_eq!(entry.changes().len(), 1);
    assert_eq!(entry.manifest().unwrap().after().inputs().len(), 2);
    assert!(project.read_file(0x1000).is_some());
    assert!(manifest_bytes(&project).is_some());
}

#[test]
fn undoing_a_change_of_the_manifest_restores_the_manifest_file() {
    let project = Project::new();
    project
        .journal
        .append(&manifest_request(
            person(),
            vec![ManifestEdit::set_policy(heuristics_first())],
        ))
        .unwrap()
        .continue_value()
        .expect("append completed");
    let reverter = attribution(TrackingLevel::Complete, "mcp", "someone-else");

    let outcome = project
        .journal
        .revert(Sequence::new(1), None, reverter.clone())
        .unwrap()
        .continue_value()
        .expect("revert completed");

    assert_eq!(outcome.sequence(), Some(Sequence::new(2)));
    let default = ProjectManifest::builder().build();
    assert_eq!(project.journal.manifest().unwrap(), default);
    assert_eq!(manifest_bytes(&project), Some(default.to_bytes().unwrap()));
    let entry = project.journal.entry(Sequence::new(2)).unwrap().unwrap();
    assert_eq!(entry.attribution(), &reverter);
    assert_eq!(
        entry.operation(),
        OperationKind::Revert {
            of: Sequence::new(1)
        }
    );
    project
        .journal
        .revert(Sequence::new(2), None, person())
        .unwrap()
        .continue_value()
        .expect("revert completed");
    assert_eq!(
        project.journal.manifest().unwrap().policy(),
        &heuristics_first()
    );
}

#[test]
fn an_undo_is_refused_when_the_manifest_changed_since() {
    let project = Project::new();
    project
        .journal
        .append(&manifest_request(
            person(),
            vec![ManifestEdit::add_input(input())],
        ))
        .unwrap()
        .continue_value()
        .expect("append completed");
    project
        .journal
        .append(&manifest_request(
            person(),
            vec![ManifestEdit::add_input(other_input())],
        ))
        .unwrap()
        .continue_value()
        .expect("append completed");

    let error = project
        .journal
        .revert(Sequence::new(1), None, person())
        .unwrap_err();

    assert!(matches!(
        error,
        JournalError::RevertConflict { target, file: ProjectFile::Manifest }
            if target == Sequence::new(1)
    ));
    assert_eq!(project.journal.last_sequence().unwrap(), Sequence::new(2));
}

#[test]
fn a_change_of_the_manifest_is_announced_like_any_other() {
    let project = Project::new();
    let events = project.journal.subscribe();

    project
        .journal
        .append(&manifest_request(
            person(),
            vec![ManifestEdit::add_input(input())],
        ))
        .unwrap()
        .continue_value()
        .expect("append completed");
    project
        .journal
        .append(&assert_request(&[name_claim(
            0x1000,
            "main",
            SourceClass::HumanDecision,
        )]))
        .unwrap()
        .continue_value()
        .expect("append completed");

    let first = events.try_recv().unwrap();
    assert!(first.manifest_changed());
    assert_eq!(first.elements(), []);
    let second = events.try_recv().unwrap();
    assert!(!second.manifest_changed());
}

#[test]
fn the_manifest_a_command_left_in_the_tree_is_imported_as_one_attributed_entry() {
    let project = Project::new();
    let outside = ProjectManifest::builder()
        .inputs(vec![input()])
        .policy(heuristics_first())
        .build();
    replace_file(
        &project.root().join(ProjectFile::manifest_path()),
        &outside.to_bytes().unwrap(),
    )
    .unwrap();
    let tree = TreeReader::new(&ResourceBounds::default())
        .read(&project.root())
        .unwrap();
    let external = attribution(TrackingLevel::Complete, "vcs-external", "vcs-external");

    let outcome = project
        .journal
        .import_external(&tree, None, external.clone())
        .unwrap()
        .continue_value()
        .expect("import completed");

    assert_eq!(
        outcome,
        AppendOutcome::Committed {
            sequence: Sequence::new(1)
        }
    );
    let entry = project.journal.entry(Sequence::new(1)).unwrap().unwrap();
    assert_eq!(entry.operation(), OperationKind::ExternalImport);
    assert_eq!(entry.attribution(), &external);
    assert_eq!(entry.manifest().unwrap().after(), &outside);
    assert_eq!(project.journal.manifest().unwrap(), outside);
    assert_eq!(
        project
            .journal
            .import_external(&tree, None, external)
            .unwrap()
            .continue_value()
            .expect("import completed"),
        AppendOutcome::Unchanged
    );
}

#[cfg(feature = "fault-injection")]
mod after_a_crash {
    use std::fs;
    use std::sync::Arc;

    use precision_cut_points::CutAt;
    use precision_journal::RecoveryConflict;
    use precision_journal::constants::JOURNAL_COMMITTED_BEFORE_MATERIALIZATION;

    use super::*;

    fn crashed_with_a_manifest_entry() -> Project {
        let hook = Arc::new(CutAt::new(JOURNAL_COMMITTED_BEFORE_MATERIALIZATION));
        let mut project = Project::new();
        project.journal = project.journal.with_cut_hook(hook);
        let error = project
            .journal
            .append(&manifest_request(
                person(),
                vec![ManifestEdit::set_policy(heuristics_first())],
            ))
            .unwrap_err();
        assert!(matches!(error, JournalError::Cut(_)));
        assert_eq!(
            manifest_bytes(&project),
            Some(ProjectManifest::builder().build().to_bytes().unwrap())
        );
        project.reopened()
    }

    #[test]
    fn a_manifest_entry_the_crash_left_pending_is_replayed() {
        let project = crashed_with_a_manifest_entry();

        let memory = precision_resource_bounds::ScopedMemory::new(project.journal.bounds());
        let report = project
            .journal
            .recover(None, &memory, &|| Ok(()))
            .unwrap()
            .continue_value()
            .expect("recovery completed");

        assert_eq!(report.replayed(), [Sequence::new(1)]);
        let current = project.journal.manifest().unwrap();
        assert_eq!(manifest_bytes(&project), Some(current.to_bytes().unwrap()));
        assert_eq!(current.policy(), &heuristics_first());
    }

    #[test]
    fn a_manifest_that_someone_else_wrote_meanwhile_is_a_conflict_and_is_not_overwritten() {
        let project = crashed_with_a_manifest_entry();
        let outside = ProjectManifest::builder()
            .inputs(vec![other_input()])
            .build();
        let path = project.root().join(ProjectFile::manifest_path());
        replace_file(&path, &outside.to_bytes().unwrap()).unwrap();

        let memory = precision_resource_bounds::ScopedMemory::new(project.journal.bounds());
        let error = project
            .journal
            .recover(None, &memory, &|| Ok(()))
            .unwrap_err();

        let JournalError::Recovery(conflict) = error else {
            panic!("a recovery conflict expected");
        };
        assert!(matches!(
            *conflict,
            RecoveryConflict::FileDiverged { file: ProjectFile::Manifest, sequence, .. }
                if sequence == Sequence::new(1)
        ));
        assert_eq!(fs::read(&path).unwrap(), outside.to_bytes().unwrap());
    }
}
