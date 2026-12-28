use precision_attribution::TrackedAttribution;
use precision_project_format::HeldFileWait;
use precision_store::Store;

use super::draft::Draft;
use super::journal::Journal;
use crate::tables::read_manifest;
use crate::{AppendOutcome, JournalError, ManifestChange, OperationKind, RevisionName};

impl<S: Store> Journal<S> {
    /// Advance the current canonical manifest through one complete journal transaction.
    /// A nested source stop returns `ControlFlow::Break` before committing an entry.
    ///
    /// # Errors
    /// Format admission, durable commit and pending materialization failures remain typed.
    pub fn migrate_format(
        &self,
        base: Option<RevisionName>,
        attribution: TrackedAttribution,
    ) -> Result<std::ops::ControlFlow<(), AppendOutcome>, JournalError> {
        if crate::derived::projection_entry()?.is_break() {
            return Ok(std::ops::ControlFlow::Break(()));
        }
        let started = self.clock.now();
        let _turn = Self::lock(&self.sequencer);
        let mut wait = HeldFileWait::default();
        self.write_pending_in_turn(base.as_ref(), &mut wait)?;
        let writer = self.writer_for_mutation()?;
        let before = read_manifest(&writer, &self.bounds, &self.format_version)?;
        if before.format() == &self.format_version {
            return Ok(std::ops::ControlFlow::Continue(AppendOutcome::Unchanged));
        }
        let after = before.clone().into_format(self.format_version.clone())?;
        after.to_bytes_bounded(&self.bounds)?;
        let draft = Draft::builder()
            .maybe_base(base)
            .attribution(attribution)
            .operation(OperationKind::FormatMigration)
            .changes(Vec::new())
            .manifest(ManifestChange::between(before, after))
            .build();
        self.commit_entry(writer, draft, started, &mut wait)
    }
}
