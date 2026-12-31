//! An undo judges the journal as it stands when the revert is written.

use std::fmt;
use std::ops::ControlFlow;
use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};

use precision_attribution::TrackingLevel;
use precision_clock::SystemClock;
use precision_operations::{OperationError, Operations, OperationsConfig, RevertAuthor};
use precision_project::{OpenAuthority, OpenOptions, OpenOutcome, Project};
use precision_store_redb::RedbStore;
use precision_version_control::{
    Capabilities, CheckpointRequest, CommitIdentity, CommitMetadata, CommitSummary, GitOperation,
    HistoricalProjectFile, MergeDriverRegistration, ProjectTreeWalk, RevisionId, TrackedPath,
    TreeStatus, VersionControl, VersionControlError, WrittenCheckpoint,
};
use precision_version_control_gix::GixVersionControl;

use crate::support::{Workspace, code_address, element, human, llm, parts};

type Action = Box<dyn FnOnce() + Send>;

/// The git connector, with one action run the next time the tip is read.
///
/// A revert reads the tip under the write lock of the project, before the journal is locked.
struct ActingOnTip {
    inner: GixVersionControl,
    action: Arc<Mutex<Option<Action>>>,
}

impl fmt::Debug for ActingOnTip {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ActingOnTip")
            .finish_non_exhaustive()
    }
}

impl VersionControl for ActingOnTip {
    fn capabilities(&self) -> Capabilities {
        self.inner.capabilities()
    }

    fn tip(&self) -> Result<Option<RevisionId>, VersionControlError> {
        let action = self
            .action
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        if let Some(action) = action {
            action();
        }
        self.inner.tip()
    }

    fn write_checkpoint(
        &self,
        request: &CheckpointRequest,
    ) -> Result<WrittenCheckpoint, VersionControlError> {
        self.inner.write_checkpoint(request)
    }

    fn validate_checkpoint(&self, written: &WrittenCheckpoint) -> Result<(), VersionControlError> {
        self.inner.validate_checkpoint(written)
    }

    fn advance(&self, written: &WrittenCheckpoint) -> Result<(), VersionControlError> {
        self.inner.advance(written)
    }

    fn describe_checkpoint(
        &self,
        commit: &RevisionId,
    ) -> Result<WrittenCheckpoint, VersionControlError> {
        self.inner.describe_checkpoint(commit)
    }

    fn status(&self) -> Result<TreeStatus, VersionControlError> {
        self.inner.status()
    }

    fn tracked_below(&self, folder: &Path) -> Result<Vec<TrackedPath>, VersionControlError> {
        self.inner.tracked_below(folder)
    }

    fn operation_in_progress(&self) -> Result<Option<GitOperation>, VersionControlError> {
        self.inner.operation_in_progress()
    }

    fn ensure_merge_driver(
        &self,
        merge_driver_command: &str,
    ) -> Result<MergeDriverRegistration, VersionControlError> {
        self.inner.ensure_merge_driver(merge_driver_command)
    }

    fn history(&self, limit: usize) -> Result<Vec<CommitSummary>, VersionControlError> {
        self.inner.history(limit)
    }

    fn walk_merge_history(
        &self,
        tip: &RevisionId,
        visit: &mut dyn FnMut(&RevisionId) -> ControlFlow<()>,
    ) -> Result<ControlFlow<()>, VersionControlError> {
        self.inner.walk_merge_history(tip, visit)
    }

    fn commit_metadata(
        &self,
        revision: &RevisionId,
    ) -> Result<CommitMetadata, VersionControlError> {
        self.inner.commit_metadata(revision)
    }

    fn merge_bases(
        &self,
        first: &RevisionId,
        second: &RevisionId,
    ) -> Result<Vec<RevisionId>, VersionControlError> {
        self.inner.merge_bases(first, second)
    }

    fn octopus_merge_base(
        &self,
        parents: &[RevisionId],
    ) -> Result<Option<RevisionId>, VersionControlError> {
        self.inner.octopus_merge_base(parents)
    }

    fn walk_project_tree(
        &self,
        revision: &RevisionId,
        visit: &mut dyn FnMut(&HistoricalProjectFile) -> ControlFlow<()>,
    ) -> Result<ProjectTreeWalk, VersionControlError> {
        self.inner.walk_project_tree(revision, visit)
    }

    fn read_project_file(
        &self,
        revision: &RevisionId,
        path: &str,
        limit_bytes: u64,
    ) -> Result<Option<Vec<u8>>, VersionControlError> {
        self.inner.read_project_file(revision, path, limit_bytes)
    }
}

fn open(
    workspace: &Workspace,
    action: Arc<Mutex<Option<Action>>>,
) -> Operations<RedbStore, ActingOnTip> {
    let options = OpenOptions::builder()
        .create(true)
        .identity(CommitIdentity::new("Ada Lovelace", "ada@example.test").unwrap())
        .clock(Arc::new(SystemClock))
        .build();
    let authority = OpenAuthority::new(&options)
        .unwrap()
        .continue_value()
        .expect("the opening authority must be admitted");
    let connector = ActingOnTip {
        inner: GixVersionControl::open(workspace.root()).unwrap(),
        action,
    };
    let ControlFlow::Continue(OpenOutcome::Opened { project, .. }) =
        Project::<RedbStore, ActingOnTip>::open(
            workspace.root(),
            connector,
            options,
            &authority.memory(),
            &|| authority.checkpoint(),
        )
        .unwrap()
    else {
        panic!("the project must open");
    };
    let ControlFlow::Continue(operations) = Operations::builder()
        .project(*project)
        .parts(parts())
        .config(OperationsConfig::builder().build())
        .context(authority.context())
        .build()
        .unwrap()
    else {
        panic!("the operations construction stopped");
    };
    operations
}

#[test]
fn a_human_who_undoes_and_redoes_the_entry_during_an_undo_is_seen() {
    let workspace = Workspace::new();
    let action = Arc::new(Mutex::new(None::<Action>));
    let operations = Arc::new(open(&workspace, Arc::clone(&action)));
    let person = human("mcp", "alice");
    let agent = llm("mcp", "alice", "model-one");
    let (path, input) = workspace.write_image("small.exe");
    operations
        .load_input(&path, &person)
        .unwrap()
        .continue_value()
        .expect("input loading completed");
    let own = operations
        .rename_function(element(input, code_address()), "guess", &agent)
        .unwrap()
        .continue_value()
        .expect("rename completed")
        .sequence();
    // The files are equal again afterwards: only the judgment of the entries can tell.
    let shared = Arc::downgrade(&operations);
    let decided = TrackingLevel::Complete.project(&person);
    *action.lock().unwrap() = Some(Box::new(move || {
        let operations = shared.upgrade().unwrap();
        let journal = operations.project().journal();
        let mut target = own;
        for _ in 0..2 {
            journal
                .revert(target, None, decided.clone())
                .unwrap()
                .continue_value()
                .expect("revert completed");
            target = journal.last_sequence().unwrap();
        }
    }));

    let refusal = operations.undo(None, &agent).unwrap_err();

    assert!(action.lock().unwrap().is_none(), "the human never acted");
    let redone = operations.project().journal().last_sequence().unwrap();
    assert!(
        matches!(
            refusal,
            OperationError::OwnEditNotUndoable {
                sequence,
                revert,
                author: RevertAuthor::Human,
            } if sequence == own && revert == redone
        ),
        "{refusal:?}"
    );
}
