use precision_attribution::TrackingLevel;
use precision_contract::precision::project::v1 as wire;
use precision_journal::Sequence;
use precision_operations::ProjectStatus;
use precision_project::CheckpointRun;
use precision_version_control::GitOperation;

/// The mapping of the state of the project and of a checkpoint to the messages of the project package.
///
/// No arm of a match here is a wildcard: a variant added to a domain type does not compile until it is mapped.
#[derive(Debug, Clone, Copy)]
pub struct ProjectMapping;

impl ProjectMapping {
    /// The state of the project.
    #[must_use]
    pub fn status(status: &ProjectStatus) -> wire::GetStatusResponse {
        wire::GetStatusResponse {
            tracking_level: Self::level(status.tracking_level()).into(),
            versioning_enabled: status.versioning_enabled(),
            journal_sequence: status.journal_sequence().map(Sequence::get),
            branch_tip: status.branch_tip().map(|tip| tip.as_str().to_owned()),
            checkpoint_pending: status.checkpoint_pending(),
            inputs: status.inputs().iter().map(ToString::to_string).collect(),
            git_operation: status
                .git_operation()
                .map(|operation| Self::operation(operation).into()),
            ..wire::GetStatusResponse::default()
        }
    }

    /// The checkpoint that was made, none when nothing was waiting, and the git operation that postponed the rest.
    #[must_use]
    pub fn checkpoint(run: &CheckpointRun) -> wire::CheckpointResponse {
        let checkpoint = run.last();
        wire::CheckpointResponse {
            revision: checkpoint.map(|recorded| recorded.commit().as_str().to_owned()),
            first_sequence: checkpoint.map(|recorded| recorded.range().first().get()),
            last_sequence: checkpoint.map(|recorded| recorded.range().last().get()),
            postponed_by: run
                .postponed()
                .map(|operation| Self::operation(operation).into()),
            ..wire::CheckpointResponse::default()
        }
    }

    const fn level(level: TrackingLevel) -> wire::TrackingLevel {
        match level {
            TrackingLevel::Complete => wire::TrackingLevel::TRACKING_LEVEL_COMPLETE,
            TrackingLevel::Reduced => wire::TrackingLevel::TRACKING_LEVEL_REDUCED,
            TrackingLevel::Minimal => wire::TrackingLevel::TRACKING_LEVEL_MINIMAL,
        }
    }

    const fn operation(operation: GitOperation) -> wire::GitOperation {
        match operation {
            GitOperation::Merge => wire::GitOperation::GIT_OPERATION_MERGE,
            GitOperation::CherryPick => wire::GitOperation::GIT_OPERATION_CHERRY_PICK,
            GitOperation::Revert => wire::GitOperation::GIT_OPERATION_REVERT,
            GitOperation::Rebase => wire::GitOperation::GIT_OPERATION_REBASE,
            GitOperation::ApplyMailbox => wire::GitOperation::GIT_OPERATION_APPLY_MAILBOX,
            GitOperation::Bisect => wire::GitOperation::GIT_OPERATION_BISECT,
            GitOperation::UnmergedEntries => wire::GitOperation::GIT_OPERATION_UNMERGED_ENTRIES,
        }
    }
}
