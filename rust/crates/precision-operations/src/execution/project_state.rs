use precision_binary_model::InputIdentity;
use precision_claims::ConflictRecord;
use precision_journal::Sequence;
use precision_project::{CheckpointOutcome, CheckpointReason, CheckpointRun};
use precision_store::Store;
use precision_version_control::{Capability, VersionControl};
use std::ops::ControlFlow;

use super::Operations;
use crate::error::OperationError;
use crate::results::ProjectStatus;

impl<S: Store, V: VersionControl> Operations<S, V> {
    /// Commits the changes made since the last checkpoint, if there are any.
    ///
    /// Each run of entries made under one attribution makes its own commit; the call goes on until none is left,
    /// or until a git operation in progress postpones the rest, which the run names.
    ///
    /// # Errors
    ///
    /// The errors of the project when a checkpoint fails.
    pub fn checkpoint(&self) -> Result<CheckpointRun, OperationError> {
        Ok(self
            .project
            .checkpoint_all(CheckpointReason::ExplicitSave)?)
    }

    /// Makes the checkpoint of the changes that are due, if there are any.
    ///
    /// A checkpoint is due as soon as the attribution of the changes differs from that of the run before, and once
    /// nothing changed for the idle interval of the project.
    /// An entry that is recorded and not in the tree is written first, once nothing stands in its way.
    ///
    /// # Errors
    ///
    /// The errors of the project when a checkpoint fails, and the pending entry with its cause while it cannot be
    /// written.
    pub fn checkpoint_if_due(&self) -> Result<CheckpointOutcome, OperationError> {
        self.project.write_pending_if_free()?;
        match self.project.checkpoint_due()? {
            Some(reason) => Ok(self.project.checkpoint(reason)?),
            None => Ok(CheckpointOutcome::NothingPending),
        }
    }

    /// Ends the session: every change not yet committed is checkpointed, run by run.
    ///
    /// # Errors
    ///
    /// The errors of the project when a checkpoint fails.
    pub fn end_session(&self) -> Result<CheckpointRun, OperationError> {
        Ok(self
            .project
            .checkpoint_all(CheckpointReason::SessionClose)?)
    }

    /// The state of the project.
    ///
    /// # Errors
    ///
    /// The errors of the project when the journal or the repository cannot be read.
    pub fn status(&self) -> Result<ProjectStatus, OperationError> {
        let journal = self.project.journal();
        let last = journal.last_sequence()?;
        Ok(ProjectStatus::builder()
            .tracking_level(self.tracking_level)
            .versioning_enabled(
                self.project
                    .version_control()
                    .capabilities()
                    .has(Capability::Commit),
            )
            .maybe_journal_sequence((last != Sequence::NONE).then_some(last))
            .maybe_branch_tip(self.project.version_control().tip()?)
            // An entry that is recorded and not in the tree waits too: no checkpoint can be planned over it.
            .checkpoint_pending(journal.checkpointed_through()? < last)
            .inputs(self.project.manifest()?.inputs().to_vec())
            .maybe_git_operation(self.project.version_control().operation_in_progress()?)
            .build())
    }

    /// The conflicts between claims, those about `input` only when one is given.
    /// A nested source stop returns `ControlFlow::Break` without conflicts.
    ///
    /// Exact retained acknowledgements update current attention without resolving a fact.
    ///
    /// # Errors
    ///
    /// The errors of the project when the claims cannot be read.
    pub fn conflicts(
        &self,
        input: Option<InputIdentity>,
    ) -> Result<ControlFlow<(), Vec<ConflictRecord>>, OperationError> {
        let ControlFlow::Continue(details) = self.conflict_details()? else {
            return Ok(ControlFlow::Break(()));
        };
        Ok(ControlFlow::Continue(
            details
                .into_iter()
                .filter_map(|details| details.current().cloned())
                .filter(|current| {
                    input.is_none_or(|wanted| {
                        current.evidence().conflict().fact().element().input() == Some(wanted)
                    })
                })
                .map(|current| {
                    let status = match current.attention() {
                        crate::ConflictAttention::Open => precision_claims::ConflictStatus::Open,
                        crate::ConflictAttention::Acknowledged => {
                            precision_claims::ConflictStatus::Acknowledged
                        }
                    };
                    ConflictRecord::open(current.evidence().conflict().clone()).with_status(status)
                })
                .collect(),
        ))
    }
}
