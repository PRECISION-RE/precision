use precision_store::Store;
use precision_version_control::{VersionControl, VersionControlError};

use super::project::Project;
use crate::error::ProjectError;
use crate::open::CheckpointRecovery;

impl<S: Store, V: VersionControl> Project<S, V> {
    /// Finishes or drops the checkpoint a crash left waiting for its commit.
    ///
    /// The intent was recorded before any object was written, so the branch tells how far the checkpoint came.
    /// A branch still on the parent means the checkpoint never happened and its intent is dropped. A branch on a
    /// commit that carries the journal range of the intent means the checkpoint was written and its branch
    /// moved: the commit is checked, the flushes are repeated and the checkpoint is recorded. A branch moved by
    /// someone else, for instance by a commit of the user's, leaves nothing to finish and the intent is dropped.
    pub(super) fn recover_checkpoint(&self) -> Result<CheckpointRecovery, ProjectError> {
        let Some(intent) = self.journal.pending_checkpoint()? else {
            return Ok(CheckpointRecovery::NothingPending);
        };
        let number = intent.number();
        let tip = self.version_control.tip()?;
        let parent = intent.parent().map(|parent| parent.as_str().to_owned());
        if tip.as_ref().map(|tip| tip.as_str().to_owned()) == parent {
            self.journal.abandon_checkpoint(number)?;
            return Ok(CheckpointRecovery::Abandoned { number });
        }
        let range = intent.range();
        let made_by_the_checkpoint = self
            .version_control
            .history(1)?
            .first()
            .and_then(|summary| summary.trailers().journal_span())
            .is_some_and(|span| {
                span.first() == range.first().get() && span.last() == range.last().get()
            });
        let Some(commit) = tip.filter(|_| made_by_the_checkpoint) else {
            self.journal.abandon_checkpoint(number)?;
            return Ok(CheckpointRecovery::Abandoned { number });
        };
        let unrecoverable =
            |source: VersionControlError| ProjectError::CheckpointUnrecoverable { number, source };
        let written = self
            .version_control
            .describe_checkpoint(&commit)
            .map_err(unrecoverable)?;
        self.version_control
            .validate_checkpoint(&written)
            .map_err(unrecoverable)?;
        self.version_control
            .advance(&written)
            .map_err(unrecoverable)?;
        self.journal
            .record_checkpoint(number, Self::revision_name(&commit)?)?;
        Ok(CheckpointRecovery::Completed { number, commit })
    }
}
