use std::fmt::Debug;
use std::ops::ControlFlow;
use std::path::Path;

use crate::checkpoint::{CheckpointRequest, WrittenCheckpoint};
use crate::error::VersionControlError;
use crate::history::{CommitMetadata, CommitSummary, HistoricalProjectFile, ProjectTreeWalk};
use crate::merge_driver::MergeDriverRegistration;
use crate::revision::RevisionId;
use crate::status::{GitOperation, TrackedPath, TreeStatus};
use crate::support::Capabilities;

/// Version control of the project tree.
///
/// A checkpoint is made in steps so that the caller records its intent first and can follow the order that makes
/// it durable: [`VersionControl::write_checkpoint`] writes and flushes the objects,
/// [`VersionControl::validate_checkpoint`] checks that everything the new commit reaches is there, and
/// [`VersionControl::advance`] moves the branch and flushes the reference and the index. Each implementation
/// declares what it can do, and an operation it cannot do fails with
/// [`VersionControlError::Unsupported`] instead of pretending.
pub trait VersionControl: Debug + Send + Sync {
    /// What this implementation can do.
    fn capabilities(&self) -> Capabilities;

    /// The tip of the current branch, `None` before the first commit.
    ///
    /// # Errors
    ///
    /// [`VersionControlError`] when the repository cannot be read.
    fn tip(&self) -> Result<Option<RevisionId>, VersionControlError>;

    /// Writes the objects of a checkpoint holding the project tree of the request and flushes them to the disk; no
    /// reference moves yet.
    ///
    /// # Errors
    ///
    /// [`VersionControlError::HookRefused`] when a hook refuses the commit,
    /// [`VersionControlError::CheckpointPathRefused`] for a file outside the project tree, and the errors of the
    /// repository.
    fn write_checkpoint(
        &self,
        request: &CheckpointRequest,
    ) -> Result<WrittenCheckpoint, VersionControlError>;

    /// Validates the checkpoint commit and its newly reached objects against their hashes.
    ///
    /// Validation uses commit objects, independently of later working-tree changes.
    /// Recovery applies the same validation to a checkpoint interrupted by a crash.
    ///
    /// # Errors
    ///
    /// [`VersionControlError::ObjectUnreadable`] when an object cannot be read.
    /// [`VersionControlError::ObjectHashMismatch`] when object bytes do not match its name.
    /// [`VersionControlError::CommitTreeMismatch`] when the commit names the wrong tree.
    /// [`VersionControlError::CommitParentMismatch`] when the commit names the wrong parent.
    fn validate_checkpoint(&self, written: &WrittenCheckpoint) -> Result<(), VersionControlError>;

    /// Moves the branch to the commit, flushes the reference, its log and the index, and runs the post-commit hook.
    ///
    /// Calling it again for a commit the branch already points at only repeats the flushes, so recovery can
    /// finish a checkpoint a crash interrupted.
    ///
    /// # Errors
    ///
    /// [`VersionControlError::TipMoved`] when the branch is neither on the parent nor on the commit.
    fn advance(&self, written: &WrittenCheckpoint) -> Result<(), VersionControlError>;

    /// The checkpoint a commit already in the repository stands for.
    ///
    /// # Errors
    ///
    /// [`VersionControlError`] when the commit cannot be read.
    fn describe_checkpoint(
        &self,
        commit: &RevisionId,
    ) -> Result<WrittenCheckpoint, VersionControlError>;

    /// Which files of the project tree differ from the tip.
    ///
    /// # Errors
    ///
    /// [`VersionControlError`] when the repository or the tree cannot be read.
    fn status(&self) -> Result<TreeStatus, VersionControlError>;

    /// What the repositories that hold `folder` track of it, in their index or in the commit of their branch.
    /// An entry is the folder when the file system reads it as the folder, however it is spelled.
    /// A folder that is a link is compared both as the link and as the folder it leads to.
    ///
    /// # Errors
    ///
    /// [`VersionControlError`] when the repository of the project cannot be read.
    fn tracked_below(&self, folder: &Path) -> Result<Vec<TrackedPath>, VersionControlError>;

    /// The git operation in progress in the repository, when one stopped before it was concluded.
    ///
    /// # Errors
    ///
    /// [`VersionControlError`] when the repository state or its index cannot be read.
    fn operation_in_progress(&self) -> Result<Option<GitOperation>, VersionControlError>;

    /// Ensures the repository runs `merge_driver_command` as the merge driver of the project tree.
    ///
    /// # Errors
    ///
    /// [`VersionControlError`] when the configuration of the repository cannot be read or written.
    fn ensure_merge_driver(
        &self,
        merge_driver_command: &str,
    ) -> Result<MergeDriverRegistration, VersionControlError>;

    /// Up to `limit` commits from the tip back along the first parents, with the attribution of their trailers.
    ///
    /// # Errors
    ///
    /// [`VersionControlError`] when the repository cannot be read.
    fn history(&self, limit: usize) -> Result<Vec<CommitSummary>, VersionControlError>;

    /// Visits reachable merge identities, pruning exact evaluated single-parent checkpoints.
    /// The visitor can stop between merges; only `Continue` indicates a complete traversal.
    ///
    /// # Errors
    /// Unsupported evaluation and graph or checkpoint assertion read failures remain typed.
    fn walk_merge_history(
        &self,
        tip: &RevisionId,
        visit: &mut dyn FnMut(&RevisionId) -> ControlFlow<()>,
    ) -> Result<ControlFlow<()>, VersionControlError>;

    /// Complete graph and provenance metadata for the exact commit.
    ///
    /// # Errors
    /// Unsupported evaluation, malformed signatures and unreadable objects or trailers.
    fn commit_metadata(&self, revision: &RevisionId)
    -> Result<CommitMetadata, VersionControlError>;

    /// All best common ancestors of two commits, in complete identity order.
    ///
    /// # Errors
    /// Unsupported evaluation and graph or object failures.
    fn merge_bases(
        &self,
        first: &RevisionId,
        second: &RevisionId,
    ) -> Result<Vec<RevisionId>, VersionControlError>;

    /// Common ancestor of every supplied parent, absent for unrelated or empty inputs.
    ///
    /// # Errors
    /// Unsupported evaluation and graph or object failures.
    fn octopus_merge_base(
        &self,
        parents: &[RevisionId],
    ) -> Result<Option<RevisionId>, VersionControlError>;

    /// Streams regular files at the exact revision in depth-first Git tree order, without loading blob bodies.
    /// The result retains the scoped project root and distinguishes completion from a caller's early stop.
    /// An absent project directory is a complete empty walk with no root identity.
    ///
    /// # Errors
    /// Unsupported evaluation, invalid root or entry paths and modes, and original object or traversal failures.
    fn walk_project_tree(
        &self,
        revision: &RevisionId,
        visit: &mut dyn FnMut(&HistoricalProjectFile) -> ControlFlow<()>,
    ) -> Result<ProjectTreeWalk, VersionControlError>;

    /// Reads a regular project-tree file at a revision within the caller's configured byte limit.
    /// Absence is distinct from an invalid path, non-regular entry or refused object size.
    ///
    /// # Errors
    /// Unsupported evaluation, path or kind refusal, exceeded size and underlying object failures.
    fn read_project_file(
        &self,
        revision: &RevisionId,
        path: &str,
        limit_bytes: u64,
    ) -> Result<Option<Vec<u8>>, VersionControlError>;
}
