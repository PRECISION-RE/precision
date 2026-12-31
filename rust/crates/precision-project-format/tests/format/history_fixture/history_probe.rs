use std::ops::ControlFlow;
use std::path::Path;
use std::sync::{
    Mutex,
    atomic::{AtomicUsize, Ordering},
};

use bon::Builder;
use precision_version_control::{
    Capabilities, CheckpointRequest, CommitMetadata, CommitSummary, DisabledVersionControl,
    GitOperation, HistoricalProjectFile, MergeDriverRegistration, ProjectTreeWalk, RevisionId,
    TrackedPath, TreeStatus, VersionControl, VersionControlError, WrittenCheckpoint,
};

#[derive(Debug, Builder)]
pub(crate) struct HistoryProbe<'a> {
    inner: &'a dyn VersionControl,
    partial_at: Option<RevisionId>,
    metadata: Option<CommitMetadata>,
    #[builder(default)]
    walks: Mutex<Vec<RevisionId>>,
    #[builder(default)]
    reads: AtomicUsize,
    #[builder(default)]
    metadata_reads: AtomicUsize,
}

impl HistoryProbe<'_> {
    pub(crate) fn walks(&self) -> Vec<RevisionId> {
        self.walks.lock().unwrap().clone()
    }

    pub(crate) fn read_count(&self) -> usize {
        self.reads.load(Ordering::Relaxed)
    }

    pub(crate) fn metadata_read_count(&self) -> usize {
        self.metadata_reads.load(Ordering::Relaxed)
    }
}

impl VersionControl for HistoryProbe<'_> {
    fn capabilities(&self) -> Capabilities {
        self.inner.capabilities()
    }
    fn tip(&self) -> Result<Option<RevisionId>, VersionControlError> {
        DisabledVersionControl.tip()
    }
    fn write_checkpoint(
        &self,
        request: &CheckpointRequest,
    ) -> Result<WrittenCheckpoint, VersionControlError> {
        DisabledVersionControl.write_checkpoint(request)
    }
    fn validate_checkpoint(&self, written: &WrittenCheckpoint) -> Result<(), VersionControlError> {
        DisabledVersionControl.validate_checkpoint(written)
    }
    fn advance(&self, written: &WrittenCheckpoint) -> Result<(), VersionControlError> {
        DisabledVersionControl.advance(written)
    }
    fn describe_checkpoint(
        &self,
        commit: &RevisionId,
    ) -> Result<WrittenCheckpoint, VersionControlError> {
        DisabledVersionControl.describe_checkpoint(commit)
    }
    fn status(&self) -> Result<TreeStatus, VersionControlError> {
        DisabledVersionControl.status()
    }
    fn tracked_below(&self, folder: &Path) -> Result<Vec<TrackedPath>, VersionControlError> {
        DisabledVersionControl.tracked_below(folder)
    }

    fn operation_in_progress(&self) -> Result<Option<GitOperation>, VersionControlError> {
        DisabledVersionControl.operation_in_progress()
    }
    fn ensure_merge_driver(
        &self,
        command: &str,
    ) -> Result<MergeDriverRegistration, VersionControlError> {
        DisabledVersionControl.ensure_merge_driver(command)
    }
    fn history(&self, limit: usize) -> Result<Vec<CommitSummary>, VersionControlError> {
        DisabledVersionControl.history(limit)
    }
    fn walk_merge_history(
        &self,
        tip: &RevisionId,
        visit: &mut dyn FnMut(&RevisionId) -> ControlFlow<()>,
    ) -> Result<ControlFlow<()>, VersionControlError> {
        DisabledVersionControl.walk_merge_history(tip, visit)
    }
    fn commit_metadata(
        &self,
        revision: &RevisionId,
    ) -> Result<CommitMetadata, VersionControlError> {
        self.metadata_reads.fetch_add(1, Ordering::Relaxed);
        self.metadata
            .clone()
            .map_or_else(|| self.inner.commit_metadata(revision), Ok)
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
        self.walks.lock().unwrap().push(revision.clone());
        let walk = self.inner.walk_project_tree(revision, visit)?;
        if self.partial_at.as_ref() == Some(revision) {
            Ok(ProjectTreeWalk::builder()
                .maybe_root(walk.root().cloned())
                .completion(ControlFlow::Break(()))
                .build())
        } else {
            Ok(walk)
        }
    }
    fn read_project_file(
        &self,
        revision: &RevisionId,
        path: &str,
        limit_bytes: u64,
    ) -> Result<Option<Vec<u8>>, VersionControlError> {
        self.reads.fetch_add(1, Ordering::Relaxed);
        self.inner.read_project_file(revision, path, limit_bytes)
    }
}
