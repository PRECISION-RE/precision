use std::ops::ControlFlow;
use std::path::Path;

use gix::ObjectId;
use precision_version_control::{
    Capabilities, Capability, CheckpointRequest, CommitIdentity, CommitMetadata, CommitSummary,
    GitOperation, HistoricalProjectFile, MergeDriverRegistration, PrecisionTrailers,
    ProjectTreeWalk, RevisionId, TrackedPath, TreeStatus, VersionControl, VersionControlError,
    WrittenCheckpoint,
};

use crate::checkpoint::differences::{differing_paths, managed_files, working_blobs};
use crate::checkpoint::project_files;
use crate::repository::GixVersionControl;

impl VersionControl for GixVersionControl {
    fn walk_merge_history(
        &self,
        tip: &RevisionId,
        visit: &mut dyn FnMut(&RevisionId) -> ControlFlow<()>,
    ) -> Result<ControlFlow<()>, VersionControlError> {
        self.historical_merges(tip, visit)
    }

    fn commit_metadata(
        &self,
        revision: &RevisionId,
    ) -> Result<CommitMetadata, VersionControlError> {
        self.historical_metadata(revision)
    }

    fn merge_bases(
        &self,
        first: &RevisionId,
        second: &RevisionId,
    ) -> Result<Vec<RevisionId>, VersionControlError> {
        self.historical_merge_bases(first, second)
    }

    fn octopus_merge_base(
        &self,
        parents: &[RevisionId],
    ) -> Result<Option<RevisionId>, VersionControlError> {
        self.historical_octopus_base(parents)
    }

    fn walk_project_tree(
        &self,
        revision: &RevisionId,
        visit: &mut dyn FnMut(&HistoricalProjectFile) -> ControlFlow<()>,
    ) -> Result<ProjectTreeWalk, VersionControlError> {
        self.historical_project_tree(revision, visit)
    }

    fn read_project_file(
        &self,
        revision: &RevisionId,
        path: &str,
        limit_bytes: u64,
    ) -> Result<Option<Vec<u8>>, VersionControlError> {
        self.historical_project_file(revision, path, limit_bytes)
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities::new([
            Capability::Commit,
            Capability::History,
            Capability::MergeEvaluation,
            Capability::Status,
            Capability::Hooks,
            Capability::Signing,
            Capability::MergeDriver,
        ])
    }

    fn tip(&self) -> Result<Option<RevisionId>, VersionControlError> {
        Self::tip_object(&self.repo())?
            .map(Self::revision)
            .transpose()
    }

    fn write_checkpoint(
        &self,
        request: &CheckpointRequest,
    ) -> Result<WrittenCheckpoint, VersionControlError> {
        self.write_checkpoint_objects(request)
    }

    fn validate_checkpoint(&self, written: &WrittenCheckpoint) -> Result<(), VersionControlError> {
        self.validate_written(written)
    }

    fn advance(&self, written: &WrittenCheckpoint) -> Result<(), VersionControlError> {
        self.advance_to(written)
    }

    fn describe_checkpoint(
        &self,
        commit: &RevisionId,
    ) -> Result<WrittenCheckpoint, VersionControlError> {
        let repo = self.repo();
        let id = Self::object_id(commit)?;
        let found = repo
            .find_commit(id)
            .map_err(|error| VersionControlError::git("read the commit", error))?;
        let tree = found
            .tree_id()
            .map_err(|error| VersionControlError::git("read the tree of the commit", error))?
            .detach();
        let parent = found.parent_ids().next().map(gix::Id::detach);
        Ok(WrittenCheckpoint::builder()
            .commit(commit.clone())
            .tree(Self::revision(tree)?)
            .maybe_parent(parent.map(Self::revision).transpose()?)
            .build())
    }

    fn status(&self) -> Result<TreeStatus, VersionControlError> {
        let repo = self.repo();
        let tip = Self::tip_object(&repo)?;
        let tree = tip.map(|tip| Self::tree_of(&repo, tip)).transpose()?;
        let committed = managed_files(&repo, tree)?;
        let working = working_blobs(&repo, &self.root, &project_files::collect(&self.root)?)?;
        Ok(TreeStatus::new(differing_paths(&committed, &working)))
    }

    fn tracked_below(&self, folder: &Path) -> Result<Vec<TrackedPath>, VersionControlError> {
        self.tracked_paths(folder)
    }

    fn operation_in_progress(&self) -> Result<Option<GitOperation>, VersionControlError> {
        Self::operation_of(&self.repo())
    }

    fn ensure_merge_driver(
        &self,
        merge_driver_command: &str,
    ) -> Result<MergeDriverRegistration, VersionControlError> {
        self.merge_driver_registration(merge_driver_command)
    }

    fn history(&self, limit: usize) -> Result<Vec<CommitSummary>, VersionControlError> {
        let repo = self.repo();
        let mut next: Option<ObjectId> = Self::tip_object(&repo)?;
        let mut summaries = Vec::new();
        while let Some(id) = next.filter(|_| summaries.len() < limit) {
            let commit = repo
                .find_commit(id)
                .map_err(|error| VersionControlError::git("read a commit", error))?;
            let message = commit
                .message_raw()
                .map_err(|error| VersionControlError::git("read a commit message", error))?
                .to_string();
            let author = commit.author().ok().and_then(|signature| {
                CommitIdentity::new(signature.name.to_string(), signature.email.to_string()).ok()
            });
            let parents: Vec<ObjectId> = commit.parent_ids().map(gix::Id::detach).collect();
            summaries.push(
                CommitSummary::builder()
                    .id(Self::revision(id)?)
                    .parents(
                        parents
                            .iter()
                            .copied()
                            .map(Self::revision)
                            .collect::<Result<Vec<_>, _>>()?,
                    )
                    .maybe_author(author)
                    .summary(message.lines().next().unwrap_or_default())
                    .trailers(PrecisionTrailers::of_message(&message)?)
                    .build(),
            );
            next = parents.first().copied();
        }
        Ok(summaries)
    }
}
