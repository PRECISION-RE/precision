use precision_project_format::constants::PROJECT_DIRECTORY;
use precision_project_format::{HeldFileWait, remove_leftovers};
use precision_store::{Store, StoreRead};

use super::changed_file::{ChangedFile, changed_files};
use super::journal::Journal;
use super::opening_checkpoint::OpeningCheckpoint;
use super::prepared_family_isolation::PreparedFamilyIsolation;
use crate::constants::{MATERIALIZED_KEY, MAX_ENTRIES_PER_READ};
use crate::digest::ContentDigest;
use crate::entry::JournalEntry;
use crate::error::JournalError;
use crate::numbering::Sequence;
use crate::recovery::{RecoveryConflict, RecoveryReport};
use crate::revision::RevisionName;
use crate::tables::{decode_entry, last_sequence, read_watermark, visit_entry_bytes};

impl<S: Store> Journal<S> {
    /// Brings the tree in line with the journal: clears the temporary files a crash left and materializes the
    /// entries that were durable but not yet in the tree.
    ///
    /// A pending entry is replayed only when the revision the project is on is the one it was made on and every
    /// file it touches holds either the content the entry expects to replace or the content it writes. Anything
    /// else is a [`RecoveryConflict`], returned before the entry touches a file, so replaying never overwrites
    /// work the entry was not made on. Entries are replayed in order, each followed by its watermark, so a
    /// recovery interrupted by a crash resumes where it stopped. Call it before admitting any client.
    /// A nested source stop returns `ControlFlow::Break` without a recovery report.
    /// The supplied memory and checkpoint govern catalogue verification.
    ///
    /// # Errors
    ///
    /// [`JournalError::Recovery`] on a conflict, and the errors of the store and of the file system.
    pub fn recover<A>(
        &self,
        current_base: Option<&RevisionName>,
        memory: &precision_resource_bounds::ScopedMemory<'_, A>,
        checkpoint: &dyn Fn() -> Result<(), JournalError>,
    ) -> Result<std::ops::ControlFlow<(), RecoveryReport>, JournalError>
    where
        A: precision_resource_bounds::ResourceAdmission<Error: Into<crate::DerivedError>> + ?Sized,
    {
        self.recover_with_output(
            current_base,
            memory,
            &OpeningCheckpoint::journal(checkpoint),
            |report, isolation| {
                self.publish_accepted_isolations([None, isolation])?;
                Ok(report)
            },
        )
    }

    /// Recovers an opening Journal while keeping its isolation pending through the enclosing open.
    ///
    /// The opening Journal is exclusively owned by that tentative operation.
    ///
    /// # Errors
    /// The same original source, admission and store refusals as recovery.
    pub fn prepare_recovery_for_open<'workspace, A>(
        &mut self,
        current_base: Option<&RevisionName>,
        memory: &'workspace precision_resource_bounds::ScopedMemory<'_, A>,
        checkpoint: &dyn Fn() -> Result<(), JournalError>,
    ) -> Result<
        std::ops::ControlFlow<(), (RecoveryReport, Option<PreparedFamilyIsolation<'workspace>>)>,
        JournalError,
    >
    where
        A: precision_resource_bounds::ResourceAdmission<Error: Into<crate::DerivedError>> + ?Sized,
    {
        self.prepare_recovery_with_checkpoint(
            current_base,
            memory,
            &OpeningCheckpoint::journal(checkpoint),
        )
    }

    /// Recovers a tentative opening journal under the original opening checkpoint.
    ///
    /// # Errors
    /// The original source, admission and store refusals.
    pub fn prepare_recovery_with_checkpoint<'workspace, A>(
        &mut self,
        current_base: Option<&RevisionName>,
        memory: &'workspace precision_resource_bounds::ScopedMemory<'_, A>,
        checkpoint: &OpeningCheckpoint<'_>,
    ) -> Result<
        std::ops::ControlFlow<(), (RecoveryReport, Option<PreparedFamilyIsolation<'workspace>>)>,
        JournalError,
    >
    where
        A: precision_resource_bounds::ResourceAdmission<Error: Into<crate::DerivedError>> + ?Sized,
    {
        self.recover_with_output(current_base, memory, checkpoint, |report, isolation| {
            Ok((report, isolation))
        })
    }

    fn recover_with_output<'workspace, A, Output>(
        &self,
        current_base: Option<&RevisionName>,
        memory: &'workspace precision_resource_bounds::ScopedMemory<'_, A>,
        opening: &OpeningCheckpoint<'_>,
        finish: impl FnOnce(
            RecoveryReport,
            Option<PreparedFamilyIsolation<'workspace>>,
        ) -> Result<Output, JournalError>,
    ) -> Result<std::ops::ControlFlow<(), Output>, JournalError>
    where
        A: precision_resource_bounds::ResourceAdmission<Error: Into<crate::DerivedError>> + ?Sized,
    {
        let checkpoint = || opening.check();
        if crate::derived::projection_entry()?.is_break() {
            return Ok(std::ops::ControlFlow::Break(()));
        }
        let checked = checkpoint();
        if crate::derived::projection_entry()?.is_break() {
            return Ok(std::ops::ControlFlow::Break(()));
        }
        checked?;
        let _turn = Self::lock(&self.sequencer);
        let project = precision_no_follow::hold(&self.root, PROJECT_DIRECTORY)
            .map_err(|error| Self::look_failure(&self.root, error))?;
        let leftovers =
            remove_leftovers(&project).map_err(|source| JournalError::LeftoverRemoval {
                path: project.to_path_buf(),
                source,
            })?;
        drop(project);
        let mut wait = HeldFileWait::default();
        let (materialized, last) = {
            let reader = self.store.read()?;
            (
                read_watermark(&reader, MATERIALIZED_KEY, &self.bounds)?,
                last_sequence(&reader, &self.bounds)?,
            )
        };
        let mut replayed = Vec::new();
        let mut next = materialized.next();
        while let Some(first) = next.filter(|first| *first <= last) {
            let batch = self.read_entries(first, MAX_ENTRIES_PER_READ)?;
            let Some(final_entry) = batch.last().map(JournalEntry::sequence) else {
                break;
            };
            for entry in &batch {
                let checked = checkpoint();
                if crate::derived::projection_entry()?.is_break() {
                    return Ok(std::ops::ControlFlow::Break(()));
                }
                checked?;
                let replayable = self.check_replayable(entry, current_base, &mut wait);
                if crate::derived::projection_entry()?.is_break() {
                    return Ok(std::ops::ControlFlow::Break(()));
                }
                replayable?;
                let materialized = self.materialize(entry, &mut wait);
                if crate::derived::projection_entry()?.is_break() {
                    return Ok(std::ops::ControlFlow::Break(()));
                }
                materialized?;
                self.mark_materialized(entry.sequence())?;
                replayed.push(entry.sequence());
            }
            next = final_entry.next();
        }
        let mut isolation = None;
        let std::ops::ControlFlow::Continue(initialization) =
            self.prepare_derived_catalog(memory, opening, &mut isolation)?
        else {
            return Ok(std::ops::ControlFlow::Break(()));
        };
        if let crate::derived::CatalogInitialization::Pending { sequence } = initialization {
            return Err(JournalError::NotMaterialized { sequence });
        }
        let checked = checkpoint();
        if crate::derived::projection_entry()?.is_break() {
            return Ok(std::ops::ControlFlow::Break(()));
        }
        checked?;
        finish(RecoveryReport::new(replayed, leftovers), isolation)
            .map(std::ops::ControlFlow::Continue)
    }

    /// Reads up to `limit` entries starting at `first`.
    pub(super) fn read_entries(
        &self,
        first: Sequence,
        limit: usize,
    ) -> Result<Vec<JournalEntry>, JournalError> {
        Self::read_entries_in(&self.store.read()?, first, limit, &self.bounds)
    }

    /// Reads up to `limit` entries starting at `first` from the snapshot `reader`.
    pub(super) fn read_entries_in(
        reader: &impl StoreRead,
        first: Sequence,
        limit: usize,
        bounds: &precision_resource_bounds::ResourceBounds,
    ) -> Result<Vec<JournalEntry>, JournalError> {
        use precision_resource_bounds::ResourceBound;
        use std::ops::ControlFlow;

        let mut batch = Vec::new();
        let limit = limit.min(MAX_ENTRIES_PER_READ);
        if limit == 0 {
            return Ok(batch);
        }
        let mut held = 0;
        visit_entry_bytes(reader, bounds, first, 0, |sequence, bytes| {
            // Stop before decoding the next page. A single oversized row must never look like EOF.
            let total = bounds.checked_total(ResourceBound::PassMemory, held, bytes.len() as u64);
            if !batch.is_empty()
                && matches!(
                    total,
                    Err(precision_resource_bounds::ResourceBoundError::LimitReached { .. })
                )
            {
                return Ok(ControlFlow::Break(()));
            }
            held = total?;
            batch.push(decode_entry(sequence, bytes, bounds)?);
            Ok(if batch.len() == limit {
                ControlFlow::Break(())
            } else {
                ControlFlow::Continue(held)
            })
        })?;
        Ok(batch)
    }

    /// Refuses `entry` when replaying it could overwrite work it was not made on.
    pub(super) fn check_replayable(
        &self,
        entry: &JournalEntry,
        current_base: Option<&RevisionName>,
        wait: &mut HeldFileWait,
    ) -> Result<(), JournalError> {
        if entry.base() != current_base {
            return Err(RecoveryConflict::BaseMoved {
                sequence: entry.sequence(),
                recorded: entry.base().cloned(),
                current: current_base.cloned(),
            }
            .into());
        }
        for changed in changed_files(entry)? {
            self.check_file(entry.sequence(), changed, wait)?;
        }
        Ok(())
    }

    /// Refuses the replay when the file holds neither the content the entry expects to replace nor the one it writes.
    fn check_file(
        &self,
        sequence: Sequence,
        changed: ChangedFile,
        wait: &mut HeldFileWait,
    ) -> Result<(), JournalError> {
        self.settle_file(
            sequence,
            changed.file,
            [changed.before, changed.after],
            wait,
        )?;
        let bytes = self.held_file_bytes(changed.file, wait)?;
        let digest = ContentDigest::of(bytes.as_deref().unwrap_or_default());
        if digest != changed.before && digest != changed.after {
            let found = bytes.is_some().then_some(digest);
            return Err(RecoveryConflict::FileDiverged {
                sequence,
                file: changed.file,
                expected_before: changed.before,
                expected_after: changed.after,
                found,
            }
            .into());
        }
        Ok(())
    }
}
