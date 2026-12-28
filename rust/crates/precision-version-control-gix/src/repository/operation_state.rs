use gix::index::entry::Stage;
use gix::state::InProgress;
use precision_version_control::{GitOperation, VersionControlError};

use super::gix_version_control::GixVersionControl;

impl GixVersionControl {
    /// The git operation a repository is in, from its state files first and then from its unmerged index entries.
    pub(crate) fn operation_of(
        repo: &gix::Repository,
    ) -> Result<Option<GitOperation>, VersionControlError> {
        if let Some(state) = repo.state() {
            return Ok(Some(operation_of_state(&state)));
        }
        let index = repo
            .try_index()
            .map_err(|error| VersionControlError::git("read the index", error))?;
        let unmerged = index.is_some_and(|index| {
            index
                .entries()
                .iter()
                .any(|entry| entry.flags.stage() != Stage::Unconflicted)
        });
        Ok(unmerged.then_some(GitOperation::UnmergedEntries))
    }
}

/// The operation a state file of git names: sequences and interactive rebases are their operation.
fn operation_of_state(state: &InProgress) -> GitOperation {
    match state {
        InProgress::ApplyMailbox | InProgress::ApplyMailboxRebase => GitOperation::ApplyMailbox,
        InProgress::Rebase | InProgress::RebaseInteractive => GitOperation::Rebase,
        InProgress::CherryPick | InProgress::CherryPickSequence => GitOperation::CherryPick,
        InProgress::Merge => GitOperation::Merge,
        InProgress::Revert | InProgress::RevertSequence => GitOperation::Revert,
        InProgress::Bisect => GitOperation::Bisect,
    }
}
