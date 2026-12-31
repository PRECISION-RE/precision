use std::ops::ControlFlow;

use precision_journal::RevisionName;
use precision_pass_host::commit_call_change;
use precision_store::Store;
use precision_version_control::VersionControl;

use super::Operations;
use crate::error::OperationError;

impl<S: Store, V: VersionControl> Operations<S, V> {
    /// Refuses at its start a publication whose pending entries cannot be written, and writes no file.
    ///
    /// A publication writes what earlier commands left pending once its call can no longer be cancelled.
    /// Until then the files are only read, so that a cancelled call has changed none.
    /// `Break` when the call was cancelled.
    ///
    /// # Errors
    ///
    /// The refusal of [`precision_project::Project::write_pending`] for a changed file or a moved branch.
    /// The errors of the store and of the version control.
    pub(super) fn refuse_blocked_pending_writes(&self) -> Result<ControlFlow<()>, OperationError> {
        let journal = self.project.journal();
        if journal.materialized_through()? >= journal.last_sequence()? {
            return Ok(ControlFlow::Continue(()));
        }
        let base = self
            .project
            .version_control()
            .tip()?
            .map(|tip| RevisionName::new(tip.as_str()))
            .transpose()?;
        match journal.pending_divergence(base.as_ref()) {
            Ok(None) => return Ok(ControlFlow::Continue(())),
            Ok(Some(_)) => {}
            Err(cause) => {
                tracing::debug!(error = %cause, "a pending entry cannot be looked at");
            }
        }
        // The write states why the entry cannot be written, and a blocked first entry leaves every file as it was.
        // Should the block be gone meanwhile, the write happens: the call can then no longer be cancelled.
        if commit_call_change().is_break() {
            return Ok(ControlFlow::Break(()));
        }
        self.project.write_pending()?;
        Ok(ControlFlow::Continue(()))
    }
}
