//! The checkpoint policy and the checkpoint protocol driven by the project, checked by git itself.

use std::fs;
use std::sync::Arc;
use std::time::Duration;

use precision_attribution::TrackingLevel;
use precision_claims::SourceClass;
use precision_clock::{Clock, ManualClock};
use precision_journal::Sequence;
use precision_project::{
    CheckpointOutcome, CheckpointPolicy, CheckpointReason, CheckpointRecovery, OpenOptions,
    ProjectError, SystemClock,
};
use precision_project_format::{EntityPath, FormatVersion};
use precision_version_control::{GitOperation, VersionControl, VersionControlError};

use crate::common::{
    TestProject, Workspace, append_claim, attribution, element, expect_completed, identity,
    name_claim, record,
};

fn alice() -> precision_attribution::TrackedAttribution {
    attribution("cli", "alice")
}

fn bob() -> precision_attribution::TrackedAttribution {
    attribution("mcp", "bob")
}

#[test]
fn a_checkpoint_commits_the_entries_and_leaves_git_sound_with_a_clean_working_tree() {
    let workspace = Workspace::new();
    let (project, _) = workspace.open();
    append_claim(
        &project,
        &name_claim(0x1000, "main", SourceClass::HumanDecision),
        &alice(),
    );
    append_claim(
        &project,
        &name_claim(0x2000, "init", SourceClass::HumanDecision),
        &alice(),
    );

    let recorded = project
        .checkpoint(CheckpointReason::ExplicitSave)
        .unwrap()
        .into_recorded()
        .expect("a run of entries is waiting");

    assert_eq!(recorded.range().first(), Sequence::new(1));
    assert_eq!(recorded.range().last(), Sequence::new(2));
    assert_eq!(
        project.version_control().tip().unwrap().as_ref(),
        Some(recorded.commit())
    );
    workspace.assert_sound_and_clean();
    assert_eq!(
        project.journal().checkpointed_through().unwrap(),
        Sequence::new(2)
    );
    assert_eq!(project.journal().pending_checkpoint().unwrap(), None);
    assert_eq!(
        project
            .checkpoint(CheckpointReason::ExplicitSave)
            .unwrap()
            .into_recorded(),
        None
    );
    let files = workspace.git_output(&["ls-tree", "-r", "--name-only", "HEAD"]);
    assert!(files.contains("precision/project.json"));
    assert!(files.contains("000000000000/1000.jsonl"));
}

#[test]
fn a_checkpoint_never_mixes_two_attribution_tuples() {
    let workspace = Workspace::new();
    let (project, _) = workspace.open();
    append_claim(
        &project,
        &name_claim(0x1000, "a", SourceClass::HumanDecision),
        &alice(),
    );
    append_claim(
        &project,
        &name_claim(0x2000, "b", SourceClass::HumanDecision),
        &alice(),
    );
    append_claim(
        &project,
        &name_claim(0x3000, "c", SourceClass::HumanDecision),
        &bob(),
    );

    let recorded = project
        .checkpoint_all(CheckpointReason::ExplicitSave)
        .unwrap()
        .into_recorded();

    assert_eq!(recorded.len(), 2);
    assert_eq!(
        (
            recorded[0].range().first().get(),
            recorded[0].range().last().get()
        ),
        (1, 2)
    );
    assert_eq!(
        (
            recorded[1].range().first().get(),
            recorded[1].range().last().get()
        ),
        (3, 3)
    );
    let history = project.version_control().history(10).unwrap();
    assert_eq!(history[0].trailers().client(), Some("mcp"));
    assert_eq!(history[1].trailers().client(), Some("cli"));
    workspace.assert_sound_and_clean();
}

#[test]
fn a_checkpoint_commits_the_tree_as_its_own_entries_left_it() {
    let workspace = Workspace::new();
    let (project, _) = workspace.open();
    append_claim(
        &project,
        &name_claim(0x1000, "a", SourceClass::HumanDecision),
        &alice(),
    );
    append_claim(
        &project,
        &name_claim(0x2000, "b", SourceClass::HumanDecision),
        &bob(),
    );

    let first = project
        .checkpoint(CheckpointReason::AttributionChanged)
        .unwrap()
        .into_recorded()
        .unwrap();

    assert_eq!(first.range().last(), Sequence::new(1));
    let files = workspace.git_output(&["ls-tree", "-r", "--name-only", "HEAD"]);
    assert!(files.contains("1000.jsonl"), "{files}");
    assert!(!files.contains("2000.jsonl"), "{files}");
    assert_eq!(
        workspace.git_output(&["status", "--porcelain", "--untracked-files=all"]),
        format!(
            "?? {}\n",
            EntityPath::for_element(element(0x2000)).relative_path()
        )
    );

    project
        .checkpoint(CheckpointReason::ExplicitSave)
        .unwrap()
        .into_recorded()
        .unwrap();

    let files = workspace.git_output(&["ls-tree", "-r", "--name-only", "HEAD"]);
    assert!(files.contains("2000.jsonl"), "{files}");
    workspace.assert_sound_and_clean();
}

#[test]
fn a_stale_temporary_file_is_not_committed() {
    let workspace = Workspace::new();
    let (project, _) = workspace.open();
    append_claim(
        &project,
        &name_claim(0x1000, "a", SourceClass::HumanDecision),
        &alice(),
    );
    let directory = workspace.file_of(0x1000).parent().unwrap().to_path_buf();
    fs::write(directory.join(".precision-abc.tmp"), "partial").unwrap();

    project
        .checkpoint(CheckpointReason::ExplicitSave)
        .unwrap()
        .into_recorded()
        .unwrap();

    let files = workspace.git_output(&["ls-tree", "-r", "--name-only", "HEAD"]);
    assert!(!files.contains(".tmp"), "{files}");
}

#[test]
fn each_tracking_level_commits_exactly_its_trailers() {
    let expected = [
        (
            TrackingLevel::Complete,
            vec![
                "Precision-Client: mcp",
                "Precision-Llm-Presence: present",
                "Precision-Model: model-test",
                "Precision-Decision-Origin: llm",
            ],
        ),
        (
            TrackingLevel::Reduced,
            vec!["Precision-Client: mcp", "Precision-Decision-Origin: llm"],
        ),
        (TrackingLevel::Minimal, vec!["Precision-Client: mcp"]),
    ];
    for (level, fields) in expected {
        let workspace = Workspace::new();
        let (project, _) = workspace.open();
        let who = level.project(&record("mcp", "operator", Some("model-test")));
        append_claim(
            &project,
            &name_claim(0x1000, "a", SourceClass::LlmDecision),
            &who,
        );

        project
            .checkpoint(CheckpointReason::ExplicitSave)
            .unwrap()
            .into_recorded()
            .unwrap();

        let mut trailers = workspace.trailers_of_last_commit();
        let tail = trailers.split_off(trailers.len() - 2);
        assert_eq!(
            tail,
            [
                "Precision-Journal-Range: 1-1".to_owned(),
                format!("Precision-Format: {}", FormatVersion::current()),
            ]
        );
        assert_eq!(trailers, fields, "{level}");
        workspace.assert_sound_and_clean();
    }
}

#[test]
fn the_commit_is_made_under_the_configured_identity() {
    let workspace = Workspace::new();
    let (project, _) = workspace.open();
    append_claim(
        &project,
        &name_claim(0x1000, "a", SourceClass::HumanDecision),
        &alice(),
    );

    project
        .checkpoint(CheckpointReason::SessionClose)
        .unwrap()
        .into_recorded()
        .unwrap();

    assert_eq!(
        workspace
            .git_output(&["log", "-1", "--format=%an <%ae>"])
            .trim(),
        format!("{} <{}>", identity().name(), identity().email())
    );
    assert!(
        workspace
            .git_output(&["log", "-1", "--format=%s"])
            .contains("session-close")
    );
}

fn open_with_clock(workspace: &Workspace, clock: Arc<ManualClock>) -> Box<TestProject> {
    let options = OpenOptions::builder()
        .create(true)
        .identity(identity())
        .checkpoint_policy(CheckpointPolicy::new(Duration::from_secs(10)))
        .clock(clock)
        .build();
    Workspace::expect_opened(workspace.try_open(options).unwrap()).0
}

#[test]
fn nothing_is_due_while_nothing_waits_or_the_idle_interval_has_not_passed() {
    let workspace = Workspace::new();
    let clock = Arc::new(ManualClock::new());
    let project = open_with_clock(&workspace, Arc::clone(&clock));
    assert_eq!(project.checkpoint_due().unwrap(), None);

    append_claim(
        &project,
        &name_claim(0x1000, "a", SourceClass::HumanDecision),
        &alice(),
    );
    clock.advance(Duration::from_secs(9));

    assert_eq!(project.checkpoint_due().unwrap(), None);
}

#[test]
fn a_checkpoint_is_due_once_nothing_changed_for_the_idle_interval() {
    let workspace = Workspace::new();
    let clock = Arc::new(ManualClock::new());
    let project = open_with_clock(&workspace, Arc::clone(&clock));
    append_claim(
        &project,
        &name_claim(0x1000, "a", SourceClass::HumanDecision),
        &alice(),
    );

    clock.advance(Duration::from_secs(10));

    assert_eq!(
        project.checkpoint_due().unwrap(),
        Some(CheckpointReason::Idle)
    );
    project
        .checkpoint(CheckpointReason::Idle)
        .unwrap()
        .into_recorded()
        .unwrap();
    assert_eq!(project.checkpoint_due().unwrap(), None);
}

#[test]
fn a_change_of_attribution_makes_a_checkpoint_due_at_once() {
    let workspace = Workspace::new();
    let clock = Arc::new(ManualClock::new());
    let project = open_with_clock(&workspace, clock);
    append_claim(
        &project,
        &name_claim(0x1000, "a", SourceClass::HumanDecision),
        &alice(),
    );
    assert_eq!(project.checkpoint_due().unwrap(), None);

    append_claim(
        &project,
        &name_claim(0x2000, "b", SourceClass::HumanDecision),
        &bob(),
    );

    assert_eq!(
        project.checkpoint_due().unwrap(),
        Some(CheckpointReason::AttributionChanged)
    );
}

#[test]
fn a_restart_keeps_the_entries_waiting_for_the_idle_checkpoint() {
    let workspace = Workspace::new();
    let (project, _) = workspace.open();
    append_claim(
        &project,
        &name_claim(0x1000, "a", SourceClass::HumanDecision),
        &alice(),
    );
    drop(project);
    let clock = Arc::new(ManualClock::new());

    let reopened = open_with_clock(&workspace, Arc::clone(&clock));
    assert_eq!(reopened.checkpoint_due().unwrap(), None);
    clock.advance(Duration::from_secs(11));

    assert_eq!(
        reopened.checkpoint_due().unwrap(),
        Some(CheckpointReason::Idle)
    );
}

#[test]
fn closing_the_session_checkpoints_every_run() {
    let workspace = Workspace::new();
    let (project, _) = workspace.open();
    append_claim(
        &project,
        &name_claim(0x1000, "a", SourceClass::HumanDecision),
        &alice(),
    );
    append_claim(
        &project,
        &name_claim(0x2000, "b", SourceClass::HumanDecision),
        &bob(),
    );

    let recorded = project.close().unwrap().into_recorded();

    assert_eq!(recorded.len(), 2);
    workspace.assert_sound_and_clean();
}

#[test]
fn an_undo_after_a_checkpoint_is_an_ordinary_change_carried_by_the_next_one() {
    let workspace = Workspace::new();
    let (project, _) = workspace.open();
    append_claim(
        &project,
        &name_claim(0x1000, "a", SourceClass::HumanDecision),
        &alice(),
    );
    project
        .checkpoint(CheckpointReason::ExplicitSave)
        .unwrap()
        .into_recorded()
        .unwrap();

    expect_completed(project.revert(Sequence::new(1), bob()).unwrap());
    assert!(!workspace.file_of(0x1000).exists());
    project
        .checkpoint(CheckpointReason::ExplicitSave)
        .unwrap()
        .into_recorded()
        .unwrap();

    workspace.assert_sound_and_clean();
    let files = workspace.git_output(&["ls-tree", "-r", "--name-only", "HEAD"]);
    assert!(!files.contains("1000.jsonl"));
    assert_eq!(
        workspace
            .git_output(&["rev-list", "--count", "HEAD"])
            .trim(),
        "2"
    );
}

#[test]
fn a_refusing_hook_fails_the_checkpoint_and_the_work_stays_durable_for_the_next_one() {
    let workspace = Workspace::new();
    let (project, _) = workspace.open();
    append_claim(
        &project,
        &name_claim(0x1000, "a", SourceClass::HumanDecision),
        &alice(),
    );
    let hook = workspace.root().join(".git/hooks/pre-commit");
    fs::create_dir_all(hook.parent().unwrap()).unwrap();
    fs::write(&hook, "#!/bin/sh\nexit 1\n").unwrap();
    make_executable(&hook);

    let error = project
        .checkpoint(CheckpointReason::ExplicitSave)
        .unwrap_err();

    assert!(matches!(
        error,
        ProjectError::VersionControl(VersionControlError::HookRefused { ref hook, .. }) if hook == "pre-commit"
    ));
    assert_eq!(project.journal().pending_checkpoint().unwrap(), None);
    assert_eq!(
        project.journal().checkpointed_through().unwrap(),
        Sequence::NONE
    );
    assert!(workspace.file_of(0x1000).is_file());

    fs::remove_file(&hook).unwrap();
    project
        .checkpoint(CheckpointReason::ExplicitSave)
        .unwrap()
        .into_recorded()
        .unwrap();
    workspace.assert_sound_and_clean();
}

#[test]
fn an_ordinary_failure_after_branch_advancement_keeps_the_intent_for_recovery() {
    let workspace = Workspace::new();
    let (project, _) = workspace.open();
    append_claim(
        &project,
        &name_claim(0x1000, "a", SourceClass::HumanDecision),
        &alice(),
    );
    let hook = workspace.root().join(".git/hooks/post-commit");
    fs::create_dir_all(hook.parent().unwrap()).unwrap();
    fs::write(&hook, "#!/bin/sh\nexit 1\n").unwrap();
    make_executable(&hook);

    let failure = project
        .checkpoint(CheckpointReason::ExplicitSave)
        .unwrap_err();

    assert!(matches!(
        failure,
        ProjectError::VersionControl(VersionControlError::HookRefused { ref hook, .. })
            if hook == "post-commit"
    ));
    let moved = project.version_control().tip().unwrap().unwrap();
    assert!(project.journal().pending_checkpoint().unwrap().is_some());
    assert_eq!(
        project.journal().checkpointed_through().unwrap(),
        Sequence::NONE
    );
    drop(project);
    fs::remove_file(&hook).unwrap();

    let (project, report) = workspace.open();

    assert_eq!(
        report.checkpoint(),
        &CheckpointRecovery::Completed {
            number: Sequence::new(1),
            commit: moved.clone(),
        }
    );
    assert_eq!(project.version_control().tip().unwrap(), Some(moved));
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

#[cfg(unix)]
fn make_executable(path: &std::path::Path) {
    use std::os::unix::fs::PermissionsExt;
    let mut permissions = fs::metadata(path).unwrap().permissions();
    permissions.set_mode(0o755);
    fs::set_permissions(path, permissions).unwrap();
}

#[cfg(not(unix))]
fn make_executable(_path: &std::path::Path) {}

#[test]
fn the_system_clock_moves_forward() {
    let clock = SystemClock;
    let first = clock.now();
    assert!(clock.now() >= first);
}

/// A repository with one checkpoint, and a merge of `side` into the current branch stopped before its conclusion.
fn workspace_with_a_merge_in_progress() -> Workspace {
    let workspace = Workspace::new();
    let (project, _) = workspace.open();
    append_claim(
        &project,
        &name_claim(0x1000, "main", SourceClass::HumanDecision),
        &alice(),
    );
    project
        .checkpoint(CheckpointReason::ExplicitSave)
        .unwrap()
        .into_recorded()
        .expect("a run of entries is waiting");
    workspace.git_output(&["branch", "side"]);
    workspace.git_output(&["checkout", "-q", "side"]);
    fs::write(workspace.root().join("side.txt"), "side\n").unwrap();
    workspace.git_output(&["add", "side.txt"]);
    workspace.git_output(&["commit", "-q", "-m", "side"]);
    workspace.git_output(&["checkout", "-q", "-"]);
    workspace.git_output(&["merge", "-q", "--no-commit", "--no-ff", "side"]);
    workspace
}

#[test]
#[cfg(feature = "fault-injection")]
fn a_merge_postpones_even_a_recorded_entry_that_has_not_reached_the_tree() {
    use precision_cut_points::CutAt;
    use precision_project::{CUT_POINT_NAMES, named_cut_point};

    let workspace = workspace_with_a_merge_in_progress();
    let (project, _) = workspace.open();
    let tip = project.version_control().tip().unwrap();
    let hook = Arc::new(CutAt::new(named_cut_point(CUT_POINT_NAMES[0]).unwrap()));
    let project = (*project).with_cut_hook(hook.clone());
    let claim = name_claim(0x2000, "pending", SourceClass::HumanDecision);
    project
        .append(bob(), vec![crate::common::assert_edit(&claim)])
        .unwrap_err();
    assert_eq!(hook.hits(), 1);
    let checkpoint = project.checkpoint(CheckpointReason::ExplicitSave).unwrap();
    assert_eq!(
        checkpoint,
        CheckpointOutcome::Postponed(GitOperation::Merge)
    );
    assert_eq!(project.version_control().tip().unwrap(), tip);
    assert!(!workspace.file_of(0x2000).exists());
    assert_eq!(
        project.journal().materialized_through().unwrap(),
        Sequence::new(1)
    );
    assert_eq!(project.journal().last_sequence().unwrap(), Sequence::new(2));
}

#[test]
fn a_checkpoint_during_a_merge_is_postponed_and_leaves_the_merge_and_the_entries_as_they_are() {
    let workspace = workspace_with_a_merge_in_progress();
    let (project, _) = workspace.open();
    let tip = project.version_control().tip().unwrap();
    let unmerged = workspace.git_output(&["ls-files", "-u"]);
    append_claim(
        &project,
        &name_claim(0x2000, "init", SourceClass::HumanDecision),
        &bob(),
    );

    assert_eq!(project.checkpoint_due().unwrap(), None);
    assert_eq!(
        project
            .checkpoint(CheckpointReason::AttributionChanged)
            .unwrap(),
        CheckpointOutcome::Postponed(GitOperation::Merge)
    );

    assert_eq!(project.version_control().tip().unwrap(), tip);
    assert_eq!(workspace.git_output(&["ls-files", "-u"]), unmerged);
    assert!(workspace.root().join(".git").join("MERGE_HEAD").exists());
    assert_eq!(
        project.journal().checkpointed_through().unwrap(),
        Sequence::new(1)
    );
    assert_eq!(project.journal().last_sequence().unwrap(), Sequence::new(2));
}

#[test]
fn a_checkpoint_waits_for_the_merge_to_conclude_and_then_records_the_entries() {
    let workspace = workspace_with_a_merge_in_progress();
    let (project, _) = workspace.open();
    append_claim(
        &project,
        &name_claim(0x2000, "init", SourceClass::HumanDecision),
        &bob(),
    );
    assert_eq!(
        project
            .checkpoint(CheckpointReason::AttributionChanged)
            .unwrap(),
        CheckpointOutcome::Postponed(GitOperation::Merge)
    );

    workspace.git_output(&["merge", "--abort"]);

    assert!(
        project
            .checkpoint(CheckpointReason::ExplicitSave)
            .unwrap()
            .into_recorded()
            .is_some()
    );
    workspace.assert_sound_and_clean();
}

#[test]
fn closing_during_a_merge_reports_the_operation_and_keeps_the_entries_waiting() {
    let workspace = workspace_with_a_merge_in_progress();
    let (project, _) = workspace.open();
    append_claim(
        &project,
        &name_claim(0x2000, "init", SourceClass::HumanDecision),
        &bob(),
    );

    let run = project.close().unwrap();

    assert!(run.last().is_none());
    assert_eq!(run.postponed(), Some(GitOperation::Merge));
    let (reopened, _) = workspace.open();
    assert_eq!(
        reopened.journal().checkpointed_through().unwrap(),
        Sequence::new(1)
    );
}

#[test]
fn an_import_after_index_loss_cannot_publish_a_false_earlier_checkpoint() {
    use precision_journal::JournalError;
    use precision_journal::constants::ENTITIES_TABLE;
    use precision_project_format::ProjectFile;
    use precision_store::{Store, StoreRead, StoreWriter};
    use precision_store_redb::RedbStore;

    let workspace = Workspace::new();
    let (project, _) = workspace.open();
    append_claim(
        &project,
        &name_claim(0x1000, "retained", SourceClass::HumanDecision),
        &alice(),
    );
    let tip = project.version_control().tip().unwrap();
    let original = fs::read(workspace.file_of(0x1000)).unwrap();
    drop(project);

    {
        let store = RedbStore::open(&workspace.root().join(".precision/state.redb")).unwrap();
        let mut writer = store.write().unwrap();
        let row = writer.last(ENTITIES_TABLE).unwrap().unwrap();
        assert_eq!(row.value(), original);
        writer.delete(ENTITIES_TABLE, row.key()).unwrap();
        writer.commit().unwrap();
    }
    // Opening imports the file again, using the damaged index as its before-image.
    let (project, _) = workspace.open();
    assert_eq!(project.journal().last_sequence().unwrap(), Sequence::new(2));
    let file = ProjectFile::Entity(EntityPath::for_element(element(0x1000)));
    let refused = project
        .checkpoint(CheckpointReason::ExplicitSave)
        .unwrap_err();
    assert!(
        matches!(refused, ProjectError::Journal(JournalError::HistoryImageMismatch {
        file: actual, sequence,
    }) if actual == file && sequence == Sequence::new(2)),
        "{refused:?}"
    );
    assert_eq!(project.version_control().tip().unwrap(), tip);
    assert_eq!(
        project.journal().checkpointed_through().unwrap(),
        Sequence::NONE
    );
    assert!(project.journal().pending_checkpoint().unwrap().is_none());
    assert_eq!(fs::read(workspace.file_of(0x1000)).unwrap(), original);
    workspace.assert_sound();
}

#[cfg(windows)]
#[test]
fn a_pending_entry_written_by_a_command_that_changes_nothing_starts_the_idle_interval() {
    use std::os::windows::fs::OpenOptionsExt;

    use precision_journal::AppendOutcome;

    use crate::common::assert_edit;

    /// Sharing of a handle that lets others read, and neither write nor delete.
    const SHARE_READ: u32 = 0x0001;

    let workspace = Workspace::new();
    let clock = Arc::new(ManualClock::new());
    let first = name_claim(0x1000, "a", SourceClass::HumanDecision);
    {
        let project = open_with_clock(&workspace, Arc::clone(&clock));
        append_claim(&project, &first, &alice());
        project
            .checkpoint_all(CheckpointReason::ExplicitSave)
            .unwrap();
    }
    let project = open_with_clock(&workspace, Arc::clone(&clock));
    assert_eq!(project.checkpoint_due().unwrap(), None);
    let held = fs::OpenOptions::new()
        .read(true)
        .share_mode(SHARE_READ)
        .open(workspace.file_of(0x1000))
        .unwrap();
    let second = name_claim(0x1000, "b", SourceClass::HumanDecision);
    project
        .append(alice(), vec![assert_edit(&second)])
        .unwrap_err();
    drop(held);

    let outcome = project
        .append(alice(), vec![assert_edit(&first)])
        .unwrap()
        .continue_value()
        .expect("append completed");

    assert_eq!(outcome, AppendOutcome::Unchanged);
    clock.advance(Duration::from_secs(10));
    assert_eq!(
        project.checkpoint_due().unwrap(),
        Some(CheckpointReason::Idle)
    );
}
