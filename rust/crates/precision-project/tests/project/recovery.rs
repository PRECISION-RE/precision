//! The project killed at each named cut point of a transaction and of a checkpoint recovers to one consistent
//! state of the journal, the tree and the branch tip before it admits any client.

use std::sync::Arc;

use precision_claims::SourceClass;
use precision_cut_points::CutAt;
use precision_journal::Sequence;
use precision_project::{
    CUT_POINT_NAMES, CheckpointReason, CheckpointRecovery, ProjectError, named_cut_point,
};
use precision_project_format::ProjectFile;
use precision_version_control::VersionControl;

use crate::common::{
    TestProject, Workspace, append_claim, assert_edit, attribution, heuristics_first, name_claim,
    options, with_opening_memory,
};

#[test]
fn opening_preserves_an_oversized_pending_file_until_a_healthy_retry() {
    use std::error::Error;

    use precision_journal::JournalError;
    use precision_project::OpenOptions;
    use precision_project_format::{EntityFile, ProjectManifest, ReadError, replace_file};
    use precision_resource_bounds::{ResourceBound, ResourceBoundError, ResourceBounds};

    let workspace = Workspace::new();
    let claim = name_claim(0x1000, "pending", SourceClass::HumanDecision);
    let expected = EntityFile::builder()
        .element(claim.content().element())
        .claims([claim.clone()])
        .build()
        .unwrap()
        .to_bytes()
        .unwrap();
    let limit =
        expected.len() as u64 + ProjectManifest::builder().build().to_bytes().unwrap().len() as u64;
    let (project, hook) = open_cut_at(&workspace, CUT_POINT_NAMES[0]);
    project
        .append(attribution("cli", "operator"), vec![assert_edit(&claim)])
        .unwrap_err();
    assert_eq!(hook.hits(), 1);
    assert_eq!(project.journal().last_sequence().unwrap(), Sequence::new(1));
    assert_eq!(
        project.journal().materialized_through().unwrap(),
        Sequence::NONE
    );
    drop(project);
    let path = workspace.file_of(0x1000);
    let oversized = vec![b'x'; usize::try_from(limit + 1).unwrap()];
    replace_file(&path, &oversized).unwrap();
    let bounds = ResourceBounds::builder()
        .project_file_size_bytes(limit)
        .build();
    let open_options = OpenOptions::builder()
        .bounds(bounds)
        .identity(crate::common::identity())
        .build();
    let Err(error) = workspace.try_open(open_options) else {
        panic!("oversized pending bytes must refuse opening");
    };
    let journal = error
        .source()
        .unwrap()
        .downcast_ref::<JournalError>()
        .unwrap();
    assert!(
        matches!(journal, JournalError::PhysicalFileRead { path: found, .. } if found == &path)
    );
    let read = journal
        .source()
        .unwrap()
        .downcast_ref::<ReadError>()
        .unwrap();
    assert_eq!(
        read.source().unwrap().downcast_ref::<ResourceBoundError>(),
        Some(&ResourceBoundError::LimitReached {
            bound: ResourceBound::ProjectFileSize,
            limit,
            attempted: limit + 1,
        })
    );
    assert_eq!(std::fs::read(&path).unwrap(), oversized);
    std::fs::remove_file(&path).unwrap();
    let (project, report) = workspace.open();
    assert_eq!(report.recovery().replayed(), [Sequence::new(1)]);
    assert_eq!(
        project.journal().materialized_through().unwrap(),
        Sequence::new(1)
    );
    assert_eq!(std::fs::read(path).unwrap(), expected);
}

/// The project opened with `hook` consulted by the project, its journal and the git connector.
fn open_cut_at(workspace: &Workspace, point: &str) -> (Box<TestProject>, Arc<CutAt>) {
    let hook = Arc::new(CutAt::new(
        named_cut_point(point).expect("a named cut point"),
    ));
    let connector = workspace.connector().with_cut_hook(hook.clone());
    let outcome = with_opening_memory(options(), |options, memory| {
        TestProject::open(workspace.root(), connector, options, memory, &|| Ok(()))
    })
    .unwrap();
    let (project, _) = Workspace::expect_opened(outcome);
    (Box::new((*project).with_cut_hook(hook.clone())), hook)
}

fn three_element_edit() -> Vec<precision_journal::EntityEdit> {
    [0x1000, 0x2000, 0x3000]
        .into_iter()
        .map(|address| assert_edit(&name_claim(address, "n", SourceClass::HumanDecision)))
        .collect()
}

fn assert_tree_matches_the_index(workspace: &Workspace, project: &TestProject) {
    for file in project.journal().entities().unwrap() {
        let bytes = std::fs::read(workspace.file_of_element(file.element())).unwrap();
        assert_eq!(bytes, file.to_bytes().unwrap());
    }
}

#[test]
fn a_kill_after_the_journal_commit_or_in_the_middle_of_the_materialization_is_replayed() {
    for point in [CUT_POINT_NAMES[0], CUT_POINT_NAMES[1]] {
        let workspace = Workspace::new();
        let (project, hook) = open_cut_at(&workspace, point);

        let error = project
            .append(attribution("cli", "operator"), three_element_edit())
            .unwrap_err();

        assert!(matches!(error, ProjectError::Journal(_)), "{point}");
        assert_eq!(hook.hits(), 1, "{point}");
        drop(project);

        let (project, report) = workspace.open();
        assert_eq!(report.recovery().replayed(), [Sequence::new(1)], "{point}");
        assert_eq!(report.checkpoint(), &CheckpointRecovery::NothingPending);
        assert_tree_matches_the_index(&workspace, &project);
        project
            .checkpoint(CheckpointReason::ExplicitSave)
            .unwrap()
            .into_recorded()
            .unwrap();
        workspace.assert_sound_and_clean();
    }
}

#[test]
fn a_kill_after_the_intent_or_after_the_objects_drops_the_checkpoint_and_the_next_one_succeeds() {
    for point in [CUT_POINT_NAMES[2], CUT_POINT_NAMES[3]] {
        let workspace = Workspace::new();
        let (project, hook) = open_cut_at(&workspace, point);
        append_claim(
            &project,
            &name_claim(0x1000, "a", SourceClass::HumanDecision),
            &attribution("cli", "operator"),
        );

        let error = project
            .checkpoint(CheckpointReason::ExplicitSave)
            .unwrap_err();

        assert!(
            matches!(
                error,
                ProjectError::Interrupted { .. } | ProjectError::VersionControl(_)
            ),
            "{point}"
        );
        assert_eq!(hook.hits(), 1, "{point}");
        assert!(
            project.journal().pending_checkpoint().unwrap().is_some(),
            "the crash leaves the intent"
        );
        drop(project);

        let (project, report) = workspace.open();
        assert_eq!(
            report.checkpoint(),
            &CheckpointRecovery::Abandoned {
                number: Sequence::new(1)
            },
            "{point}"
        );
        assert_eq!(project.journal().pending_checkpoint().unwrap(), None);
        assert_eq!(project.version_control().tip().unwrap(), None);
        let recorded = project
            .checkpoint(CheckpointReason::ExplicitSave)
            .unwrap()
            .into_recorded()
            .unwrap();
        assert_eq!(recorded.number(), Sequence::new(1), "{point}");
        assert_eq!(recorded.range().first(), Sequence::new(1), "{point}");
        workspace.assert_sound_and_clean();
    }
}

#[test]
fn a_kill_after_the_branch_moved_finishes_the_checkpoint_on_the_next_open() {
    for point in [CUT_POINT_NAMES[4], CUT_POINT_NAMES[5]] {
        let workspace = Workspace::new();
        let (project, hook) = open_cut_at(&workspace, point);
        append_claim(
            &project,
            &name_claim(0x1000, "a", SourceClass::HumanDecision),
            &attribution("cli", "operator"),
        );

        project
            .checkpoint(CheckpointReason::ExplicitSave)
            .unwrap_err();

        assert_eq!(hook.hits(), 1, "{point}");
        let moved_tip = super::common::tip(&workspace).expect("the branch moved");
        drop(project);

        let (project, report) = workspace.open();
        let CheckpointRecovery::Completed { number, commit } = report.checkpoint().clone() else {
            panic!(
                "the checkpoint must be completed at {point}: {:?}",
                report.checkpoint()
            );
        };
        assert_eq!(number, Sequence::new(1), "{point}");
        assert_eq!(commit.as_str(), moved_tip, "{point}");
        assert_eq!(project.journal().pending_checkpoint().unwrap(), None);
        assert_eq!(
            project.journal().checkpointed_through().unwrap(),
            Sequence::new(1)
        );
        assert_eq!(
            project
                .checkpoint(CheckpointReason::ExplicitSave)
                .unwrap()
                .into_recorded(),
            None
        );
        workspace.assert_sound_and_clean();
    }
}

#[test]
fn a_commit_of_the_user_made_after_a_crashed_checkpoint_leaves_nothing_to_finish() {
    let workspace = Workspace::new();
    let (project, _hook) = open_cut_at(&workspace, CUT_POINT_NAMES[3]);
    append_claim(
        &project,
        &name_claim(0x1000, "a", SourceClass::HumanDecision),
        &attribution("cli", "operator"),
    );
    project
        .checkpoint(CheckpointReason::ExplicitSave)
        .unwrap_err();
    drop(project);
    std::fs::write(workspace.root().join("notes.txt"), "the user's own file\n").unwrap();
    workspace.git_output(&["add", "notes.txt"]);
    workspace.git_output(&["commit", "-q", "-m", "the user's own commit"]);

    let (project, report) = workspace.open();

    assert_eq!(
        report.checkpoint(),
        &CheckpointRecovery::Abandoned {
            number: Sequence::new(1)
        }
    );
    assert_eq!(project.journal().pending_checkpoint().unwrap(), None);
    project
        .checkpoint(CheckpointReason::ExplicitSave)
        .unwrap()
        .into_recorded()
        .unwrap();
    workspace.assert_sound_and_clean();
}

#[test]
fn every_named_cut_point_is_reached_and_recovered_through_the_same_table_of_names() {
    for name in CUT_POINT_NAMES {
        let workspace = Workspace::new();
        let (project, hook) = open_cut_at(&workspace, name);
        let who = attribution("cli", "operator");
        let outcome = project.append(who, three_element_edit());
        if outcome.is_ok() {
            project
                .checkpoint(CheckpointReason::ExplicitSave)
                .unwrap_err();
        }
        assert_eq!(hook.hits(), 1, "{name} must be reached");
        drop(project);

        let (project, _report) = workspace.open();
        assert_eq!(
            project.journal().pending_checkpoint().unwrap(),
            None,
            "{name}"
        );
        assert_eq!(
            project.journal().materialized_through().unwrap(),
            project.journal().last_sequence().unwrap(),
            "{name}"
        );
        assert_tree_matches_the_index(&workspace, &project);
        let pending = project.journal().checkpointed_through().unwrap()
            < project.journal().last_sequence().unwrap();
        let recorded = project
            .checkpoint_all(CheckpointReason::ExplicitSave)
            .unwrap()
            .into_recorded();
        assert_eq!(recorded.is_empty(), !pending, "{name}");
        assert_eq!(
            project.journal().checkpointed_through().unwrap(),
            project.journal().last_sequence().unwrap(),
            "{name}"
        );
        workspace.assert_sound_and_clean();
    }
}

#[test]
fn an_ordinary_open_recovers_the_manifest_between_the_two_moves_of_a_replacement() {
    use precision_project::OpenOptions;

    let workspace = Workspace::new();
    let (project, hook) = open_cut_at(&workspace, CUT_POINT_NAMES[0]);
    project
        .set_policy(heuristics_first(), attribution("cli", "operator"))
        .unwrap_err();
    assert_eq!(hook.hits(), 1);
    drop(project);
    let path = workspace.root().join(ProjectFile::manifest_path());
    let aside = path.with_extension("json.precision-aside");
    std::fs::rename(&path, &aside).unwrap();

    let opened = workspace.try_open(OpenOptions::builder().build()).unwrap();
    let (project, report) = Workspace::expect_opened(opened);
    assert!(!report.created());
    assert_eq!(report.recovery().replayed(), [Sequence::new(1)]);
    assert_eq!(project.manifest().unwrap().policy(), &heuristics_first());
    assert!(path.exists());
    assert!(!aside.exists());
}

#[test]
fn a_kill_after_the_journal_commit_of_a_change_of_the_policy_replays_the_manifest() {
    let workspace = Workspace::new();
    let (project, hook) = open_cut_at(&workspace, CUT_POINT_NAMES[0]);

    let error = project
        .set_policy(heuristics_first(), attribution("cli", "operator"))
        .unwrap_err();

    assert!(matches!(error, ProjectError::Journal(_)));
    assert_eq!(hook.hits(), 1);
    drop(project);

    let (project, report) = workspace.open();
    assert_eq!(report.recovery().replayed(), [Sequence::new(1)]);
    let manifest = project.manifest().unwrap();
    assert_eq!(manifest.policy(), &heuristics_first());
    assert_eq!(
        std::fs::read(workspace.root().join(ProjectFile::manifest_path())).unwrap(),
        manifest.to_bytes().unwrap()
    );
}

#[test]
fn keeping_an_absent_or_invalid_manifest_never_closes_the_recovery_path() {
    use precision_journal::{DivergenceChoice, JournalError};
    use precision_project::OpenOptions;

    for missing in [true, false] {
        let workspace = Workspace::new();
        let (project, hook) = open_cut_at(&workspace, CUT_POINT_NAMES[0]);
        project
            .set_policy(heuristics_first(), attribution("cli", "operator"))
            .unwrap_err();
        assert_eq!(hook.hits(), 1);
        let path = workspace.root().join(ProjectFile::manifest_path());
        if missing {
            std::fs::remove_file(&path).unwrap();
        } else {
            std::fs::write(&path, b"broken manifest").unwrap();
        }
        let journal = project.journal();
        let entry = journal.entry(Sequence::new(1)).unwrap().unwrap();
        let inspect = || journal.pending_divergence(entry.base()).unwrap().unwrap();
        let before = journal.materialized_through().unwrap();
        let token = inspect().identity();
        let user = crate::common::record("cli", "operator", None);
        let result =
            journal.resolve_divergence(token, DivergenceChoice::KeepTree, entry.base(), &user);
        if missing {
            assert!(matches!(result, Err(JournalError::MissingReviewedManifest)));
            assert!(!path.exists());
        } else {
            assert!(matches!(result, Err(JournalError::ManifestRefused(_))));
            assert_eq!(std::fs::read(&path).unwrap(), b"broken manifest");
        }
        assert_eq!(journal.materialized_through().unwrap(), before);
        assert_eq!(inspect().identity(), token);

        let copies = journal
            .resolve_divergence(token, DivergenceChoice::KeepRecorded, entry.base(), &user)
            .unwrap();
        if missing {
            assert_eq!(copies, [] as [std::path::PathBuf; 0]);
        } else {
            assert_eq!(std::fs::read(&copies[0]).unwrap(), b"broken manifest");
        }
        drop(project);
        let outcome = workspace.try_open(OpenOptions::builder().build()).unwrap();
        let (opened, report) = Workspace::expect_opened(outcome);
        assert!(!report.created());
        assert_eq!(opened.manifest().unwrap().policy(), &heuristics_first());
    }
}
