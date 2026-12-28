//! Source controls append against one coherent policy and recover without losing assertions.
use crate::common::{
    Project, assert_edit, attribution, manifest_bytes, manifest_request, name_claim, person,
};
use precision_attribution::TrackingLevel;
use precision_claims::{
    FactKind, KindPolicy, OverrideTarget, Policy, PolicyOverride, SourceActivation,
    SourceActivationOverride, SourceClass, SourceSelector,
};
use precision_journal::{AppendOutcome, AppendRequest, JournalError, ManifestEdit, Sequence};
use precision_project_format::{ManifestError, ProjectManifest};
use precision_resource_bounds::ResourceBounds;

fn control(source: SourceClass, activation: SourceActivation) -> SourceActivationOverride {
    SourceActivationOverride::builder()
        .selector(SourceSelector::builder().source(source).build())
        .activation(activation)
        .decided_by(attribution(
            TrackingLevel::Complete,
            "mcp",
            &format!("{source:?}"),
        ))
        .build()
}

#[test]
fn concurrent_source_and_rank_controls_preserve_every_unrelated_decider() {
    let project = Project::new();
    std::thread::scope(|threads| {
        for source in SourceClass::ALL {
            let journal = &project.journal;
            threads.spawn(move || {
                let entry = control(source, SourceActivation::Disabled);
                journal
                    .append(&manifest_request(
                        entry.decided_by().clone(),
                        vec![ManifestEdit::override_source_activation(entry)],
                    ))
                    .unwrap()
                    .continue_value()
                    .expect("append completed");
            });
        }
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
    let before = project
        .journal
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot completed");
    let manifest = before.manifest();
    assert_eq!(
        manifest.policy().source_overrides().len(),
        SourceClass::ALL.len()
    );
    assert_eq!(manifest.policy().overrides().len(), FactKind::ALL.len());
    for source in SourceClass::ALL {
        let expected = control(source, SourceActivation::Disabled);
        assert!(manifest.policy().source_overrides().contains(&expected));
        assert_eq!(
            project
                .journal
                .append(&manifest_request(
                    expected.decided_by().clone(),
                    vec![ManifestEdit::override_source_activation(expected)]
                ))
                .unwrap()
                .continue_value()
                .expect("append completed"),
            AppendOutcome::Unchanged
        );
    }
    for kind in FactKind::ALL {
        let found = manifest
            .policy()
            .overrides()
            .iter()
            .find(|entry| entry.target() == &OverrideTarget::Kind { kind })
            .unwrap();
        assert_eq!(
            found.decided_by(),
            &attribution(TrackingLevel::Complete, "cli", &kind.to_string())
        );
        assert_eq!(found.policy().ranking(), []);
    }
    let after = project
        .journal
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot completed");
    assert_eq!(after.sequence(), before.sequence());
    assert_eq!(after.manifest(), before.manifest());
    let expected = manifest.clone();
    let project = project.reopened();
    assert_eq!(project.journal.manifest().unwrap(), expected);
    assert_eq!(manifest_bytes(&project), Some(expected.to_bytes().unwrap()));
}

#[test]
fn source_control_growth_refuses_the_whole_assertion_transaction_before_durability() {
    let entry = control(SourceClass::DebugInformation, SourceActivation::Disabled);
    let expected = ProjectManifest::builder()
        .build()
        .with_policy(Policy::default().with_source_override(entry.clone()));
    let size = expected.to_bytes().unwrap().len() as u64;
    let claim = name_claim(0x1000, "retained", SourceClass::HumanDecision);
    for (limit, accepted) in [(size - 1, false), (size, true)] {
        let project = Project::with_bounds(
            ResourceBounds::builder()
                .project_file_size_bytes(limit)
                .build(),
        );
        let before = project
            .journal
            .arbitration_snapshot()
            .unwrap()
            .continue_value()
            .expect("snapshot completed");
        let request = AppendRequest::builder()
            .attribution(entry.decided_by().clone())
            .edits(vec![assert_edit(&claim)])
            .manifest_edits(vec![ManifestEdit::override_source_activation(
                entry.clone(),
            )])
            .build();
        let outcome = project.journal.append(&request);
        if accepted {
            assert_eq!(
                outcome
                    .unwrap()
                    .continue_value()
                    .expect("append completed")
                    .sequence(),
                Some(Sequence::new(1))
            );
            assert_eq!(project.journal.manifest().unwrap(), expected);
            assert_eq!(
                project
                    .journal
                    .entity(claim.content().element())
                    .unwrap()
                    .claims(),
                std::slice::from_ref(&claim)
            );
        } else {
            assert!(matches!(
                outcome,
                Err(JournalError::ManifestRefused(ManifestError::Bound(_)))
            ));
            let after = project
                .journal
                .arbitration_snapshot()
                .unwrap()
                .continue_value()
                .expect("snapshot completed");
            assert_eq!(after.sequence(), before.sequence());
            assert_eq!(after.manifest(), before.manifest());
            assert_eq!(after.entities(), before.entities());
            assert_eq!(project.read_file(0x1000), None);
            assert_eq!(
                manifest_bytes(&project),
                Some(before.manifest().to_bytes().unwrap())
            );
        }
    }
}

#[test]
fn source_controls_undo_redo_and_restart_retain_exact_original_deciders() {
    for level in [
        TrackingLevel::Complete,
        TrackingLevel::Reduced,
        TrackingLevel::Minimal,
    ] {
        let project = Project::new();
        let decider = attribution(level, "mcp", "reviewer");
        let entry = SourceActivationOverride::builder()
            .selector(
                SourceSelector::builder()
                    .source(SourceClass::ForeignImport)
                    .build(),
            )
            .activation(SourceActivation::Disabled)
            .decided_by(decider.clone())
            .build();
        let before = project.journal.manifest().unwrap();
        project
            .journal
            .append(&manifest_request(
                decider.clone(),
                vec![ManifestEdit::override_source_activation(entry.clone())],
            ))
            .unwrap()
            .continue_value()
            .expect("append completed");
        let after = project.journal.manifest().unwrap();
        let journal_entry = project.journal.entry(Sequence::new(1)).unwrap().unwrap();
        assert_eq!(journal_entry.attribution(), &decider);
        assert_eq!(journal_entry.manifest().unwrap().after(), &after);
        assert_eq!(
            after.policy().source_overrides(),
            std::slice::from_ref(&entry)
        );
        project
            .journal
            .revert(Sequence::new(1), None, person())
            .unwrap()
            .continue_value()
            .expect("revert completed");
        assert_eq!(project.journal.manifest().unwrap(), before);
        project
            .journal
            .revert(Sequence::new(2), None, person())
            .unwrap()
            .continue_value()
            .expect("revert completed");
        assert_eq!(project.journal.manifest().unwrap(), after);
        let project = project.reopened();
        assert_eq!(project.journal.manifest().unwrap(), after);
        assert_eq!(manifest_bytes(&project), Some(after.to_bytes().unwrap()));
    }
}

#[cfg(feature = "fault-injection")]
#[test]
fn interrupted_source_control_materialization_replays_the_attributed_policy() {
    use precision_cut_points::CutAt;
    use precision_journal::constants::JOURNAL_COMMITTED_BEFORE_MATERIALIZATION;
    use std::sync::Arc;
    let entry = control(SourceClass::ForeignImport, SourceActivation::Disabled);
    let mut project = Project::new();
    project.journal = project.journal.with_cut_hook(Arc::new(CutAt::new(
        JOURNAL_COMMITTED_BEFORE_MATERIALIZATION,
    )));
    let before = manifest_bytes(&project);
    let error = project
        .journal
        .append(&manifest_request(
            entry.decided_by().clone(),
            vec![ManifestEdit::override_source_activation(entry.clone())],
        ))
        .unwrap_err();
    assert!(matches!(error, JournalError::Cut(_)));
    assert_eq!(manifest_bytes(&project), before);
    let project = project.reopened();
    let memory = precision_resource_bounds::ScopedMemory::new(project.journal.bounds());
    let report = project
        .journal
        .recover(None, &memory, &|| Ok(()))
        .unwrap()
        .continue_value()
        .expect("recovery completed");
    assert_eq!(report.replayed(), [Sequence::new(1)]);
    let current = project.journal.manifest().unwrap();
    assert_eq!(
        current.policy().source_overrides(),
        std::slice::from_ref(&entry)
    );
    assert_eq!(manifest_bytes(&project), Some(current.to_bytes().unwrap()));
    assert_eq!(
        project
            .journal
            .entry(Sequence::new(1))
            .unwrap()
            .unwrap()
            .attribution(),
        entry.decided_by()
    );
}

#[test]
fn source_control_history_survives_one_sided_policy_merge_and_external_import() {
    use crate::common::input;
    use precision_project_format::{ManifestMerge, ProjectFile, TreeReader, replace_file};
    let project = Project::new();
    let base = project.journal.manifest().unwrap();
    project
        .journal
        .append(&manifest_request(
            person(),
            vec![ManifestEdit::add_input(input())],
        ))
        .unwrap()
        .continue_value()
        .expect("append completed");
    let ours = project.journal.manifest().unwrap();
    let first = control(SourceClass::ForeignImport, SourceActivation::Disabled);
    let second = control(SourceClass::DebugInformation, SourceActivation::Enabled);
    let theirs = base.clone().with_policy(
        base.policy()
            .clone()
            .with_source_override(first.clone())
            .with_source_override(second.clone()),
    );
    let merge =
        ManifestMerge::merge(Some(&base), &ours, &theirs, &ResourceBounds::default()).unwrap();
    assert_eq!(merge.conflicts(), []);
    assert_eq!(merge.merged().inputs(), ours.inputs());
    assert_eq!(
        merge.merged().policy().source_overrides(),
        &[first.clone(), second.clone()]
    );
    let outside = merge.merged();
    replace_file(
        &project.root().join(ProjectFile::manifest_path()),
        &outside.to_bytes().unwrap(),
    )
    .unwrap();
    let tree = TreeReader::new(&ResourceBounds::default())
        .read(&project.root())
        .unwrap();
    let importer = attribution(TrackingLevel::Complete, "vcs-external", "importer");
    let outcome = project
        .journal
        .import_external(&tree, None, importer.clone())
        .unwrap()
        .continue_value()
        .expect("import completed");
    let sequence = outcome.sequence().unwrap();
    let entry = project.journal.entry(sequence).unwrap().unwrap();
    assert_eq!(entry.attribution(), &importer);
    assert_eq!(entry.manifest().unwrap().after(), outside);
    assert_eq!(
        project
            .journal
            .manifest()
            .unwrap()
            .policy()
            .source_overrides(),
        &[first, second]
    );
    assert_eq!(
        project
            .journal
            .import_external(&tree, None, importer)
            .unwrap()
            .continue_value()
            .expect("import completed"),
        AppendOutcome::Unchanged
    );
    project
        .journal
        .revert(sequence, None, person())
        .unwrap()
        .continue_value()
        .expect("revert completed");
    assert_eq!(project.journal.manifest().unwrap(), ours);
}
