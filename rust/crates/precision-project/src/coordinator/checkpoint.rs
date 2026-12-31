use precision_journal::{CheckpointPlan, CheckpointRecord, JournalError};
use precision_project_format::{ProjectFile, ProjectManifest};
use precision_store::Store;
use precision_version_control::{
    Capability, CheckpointFile, CheckpointRequest, JournalSpan, VersionControl,
    VersionControlError, WrittenCheckpoint,
};

use super::project::Project;
use crate::checkpointing::{CheckpointOutcome, CheckpointRun, RecordedCheckpoint};
#[cfg(feature = "fault-injection")]
use crate::constants::{CHECKPOINT_FLUSHED_BEFORE_RECORD, CHECKPOINT_INTENT_RECORDED};
use crate::error::ProjectError;
use crate::scheduling::CheckpointReason;

impl<S: Store, V: VersionControl> Project<S, V> {
    /// Tells why a checkpoint is due now, if one is.
    ///
    /// One is due at once when the attribution tuple changed, since the entries before the change form a run no
    /// later entry will join, and when nothing changed for the idle interval.
    /// Nothing is due while a git operation is in progress; the checkpoint waits for its conclusion.
    ///
    /// # Errors
    ///
    /// [`ProjectError::Journal`] when the ledger cannot be read.
    /// [`ProjectError::VersionControl`] when the repository state cannot be read.
    pub fn checkpoint_due(&self) -> Result<Option<CheckpointReason>, ProjectError> {
        if !self.version_control.capabilities().has(Capability::Commit) {
            return Ok(None);
        }
        if self.version_control.operation_in_progress()?.is_some() {
            return Ok(None);
        }
        let Some(plan) = self.journal.plan_checkpoint()? else {
            return Ok(None);
        };
        if plan.range().last() < self.journal.last_sequence()? {
            return Ok(Some(CheckpointReason::AttributionChanged));
        }
        let idle = Self::lock(&self.last_change).is_some_and(|changed| {
            self.clock.now().saturating_duration_since(changed)
                >= self.options.checkpoint_policy().idle_interval()
        });
        Ok(idle.then_some(CheckpointReason::Idle))
    }

    /// Records the next attributed entry group as a crash-recoverable checkpoint.
    ///
    /// Persists the intent durably before writing and flushing commit objects.
    /// Validates the written commit before moving and flushing branch state.
    /// Records the checkpoint after the reference, reflog and index are flushed.
    /// A version-control backend without commits produces no checkpoint.
    /// While a git operation is in progress the entries wait, and the outcome names the operation.
    /// An entry that is recorded and not in the tree is written first, and one that cannot be refuses the checkpoint.
    ///
    /// # Errors
    ///
    /// [`ProjectError`] from a refusing hook or a failing step.
    /// Failures before branch advancement drop the intent unless they represent a crash.
    /// Failures during advancement or recording retain the intent for recovery on the next open.
    pub fn checkpoint(&self, reason: CheckpointReason) -> Result<CheckpointOutcome, ProjectError> {
        if !self.version_control.capabilities().has(Capability::Commit) {
            return Ok(CheckpointOutcome::NothingPending);
        }
        let _turn = Self::lock(&self.writing);
        // A commit made while an entry is not in the tree would move the revision the entry was made on.
        // A git operation in progress postpones the checkpoint, and its revision is not the one of the entry.
        if let Some(operation) = self.version_control.operation_in_progress()? {
            return Ok(
                if self.journal.checkpointed_through()? == self.journal.last_sequence()? {
                    CheckpointOutcome::NothingPending
                } else {
                    CheckpointOutcome::Postponed(operation)
                },
            );
        }
        // A checkpoint records no command: an entry it cannot write is told as a pending one.
        self.journal
            .write_pending(self.current_base()?.as_ref())
            .map_err(JournalError::still_pending)?;
        let Some(plan) = self.journal.plan_checkpoint()? else {
            return Ok(CheckpointOutcome::NothingPending);
        };
        if let Some(operation) = self.version_control.operation_in_progress()? {
            return Ok(CheckpointOutcome::Postponed(operation));
        }
        let intent = self.journal.begin_checkpoint(&plan, self.current_base()?)?;
        cut!(self, CHECKPOINT_INTENT_RECORDED);
        let written = match self.write_checkpoint(&plan, &intent, reason) {
            Ok(written) => written,
            Err(error) => {
                if Self::is_crash(&error) {
                    // A crash leaves the intent for the recovery.
                    return Err(error);
                }
                // No branch advancement has been attempted.
                return match self.journal.abandon_checkpoint(intent.number()) {
                    Ok(()) => Err(error),
                    Err(abandon) => Err(ProjectError::CheckpointNotAbandoned {
                        number: intent.number(),
                        abandon: Box::new(abandon).into(),
                        failure: Box::new(error).into(),
                    }),
                };
            }
        };
        self.version_control.advance(&written)?;
        cut!(self, CHECKPOINT_FLUSHED_BEFORE_RECORD);
        self.journal
            .record_checkpoint(intent.number(), Self::revision_name(written.commit())?)?;
        Ok(CheckpointOutcome::Recorded(
            RecordedCheckpoint::builder()
                .number(intent.number())
                .commit(written.commit().clone())
                .range(plan.range())
                .build(),
        ))
    }

    /// Makes the checkpoints of every run of entries not yet covered, in order, for the reason given.
    ///
    /// The run stops at the first git operation in progress; the entries it leaves wait in the journal.
    ///
    /// # Errors
    ///
    /// The errors of [`Project::checkpoint`].
    pub fn checkpoint_all(&self, reason: CheckpointReason) -> Result<CheckpointRun, ProjectError> {
        let mut recorded = Vec::new();
        loop {
            match self.checkpoint(reason)? {
                CheckpointOutcome::Recorded(checkpoint) => recorded.push(checkpoint),
                CheckpointOutcome::Postponed(operation) => {
                    return Ok(CheckpointRun::new(recorded, Some(operation)));
                }
                CheckpointOutcome::NothingPending => {
                    return Ok(CheckpointRun::new(recorded, None));
                }
            }
        }
    }

    /// Ends the session: every entry not yet covered is checkpointed.
    ///
    /// # Errors
    ///
    /// The errors of [`Project::checkpoint`].
    pub fn close(self) -> Result<CheckpointRun, ProjectError> {
        self.checkpoint_all(CheckpointReason::SessionClose)
    }

    fn write_checkpoint(
        &self,
        plan: &CheckpointPlan,
        intent: &CheckpointRecord,
        reason: CheckpointReason,
    ) -> Result<WrittenCheckpoint, ProjectError> {
        let range = plan.range();
        let tree = self.journal.tree_through(range.last())?;
        let manifest_bytes =
            tree.get(&ProjectFile::Manifest)
                .ok_or_else(|| ProjectError::NotAProject {
                    path: self.root.clone(),
                })?;
        let manifest = ProjectManifest::parse_for_version(
            manifest_bytes,
            self.options.bounds(),
            self.journal.format_version(),
        )?;
        let files = tree
            .into_iter()
            .map(|(file, bytes)| CheckpointFile::new(file.relative_path(), bytes))
            .collect();
        let request = CheckpointRequest::builder()
            .attribution(plan.attribution().clone())
            .span(JournalSpan::new(range.first().get(), range.last().get()))
            .format(manifest.format().to_string())
            .summary(format!(
                "Precision checkpoint {}: {reason}",
                intent.number()
            ))
            .maybe_identity(self.options.identity().cloned())
            .files(files)
            .build();
        let written = self.version_control.write_checkpoint(&request)?;
        self.version_control.validate_checkpoint(&written)?;
        Ok(written)
    }

    /// Whether the failure stands for a crash, which leaves the half-done checkpoint to the next recovery.
    fn is_crash(error: &ProjectError) -> bool {
        matches!(
            error,
            ProjectError::Interrupted { .. }
                | ProjectError::VersionControl(VersionControlError::Interrupted { .. })
        )
    }
}
