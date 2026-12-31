//! Entries that are recorded and not yet written to the tree.

use precision_project_format::HeldFileWait;
use precision_store::Store;

use super::journal::Journal;
use crate::constants::{MATERIALIZED_KEY, MAX_ENTRIES_PER_READ};
use crate::entry::{ConflictChange, EntityChange, JournalEntry, MergeReviewChange};
use crate::error::JournalError;
use crate::events::ChangeEvent;
use crate::numbering::Sequence;
use crate::revision::RevisionName;
use crate::tables::{last_sequence, read_watermark};

impl<S: Store> Journal<S> {
    /// Whether a stopped manifest replacement can explain a missing manifest at project opening.
    ///
    /// # Errors
    ///
    /// The errors of reading the materialization watermark or the first pending entry.
    pub fn has_pending_manifest(&self) -> Result<bool, JournalError> {
        let _turn = Self::lock(&self.sequencer);
        Ok(self
            .first_pending()?
            .is_some_and(|entry| entry.manifest().is_some()))
    }

    /// The oldest entry that is not in the tree, from the same snapshot as its watermark.
    pub(super) fn first_pending(&self) -> Result<Option<JournalEntry>, JournalError> {
        let reader = self.store.read()?;
        let materialized = read_watermark(&reader, MATERIALIZED_KEY, &self.bounds)?;
        let Some(next) = materialized.next() else {
            return Ok(None);
        };
        Ok(Self::read_entries_in(&reader, next, 1, &self.bounds)?
            .into_iter()
            .next())
    }

    /// Writes every entry that is recorded and not yet in the tree, oldest first, and announces each one.
    ///
    /// `current_base` is the revision the project is on: an entry made on another one is not written.
    /// A command that changes the project does this itself before it records anything.
    /// A publication, which is given no revision, needs this call first.
    ///
    /// # Errors
    /// [`JournalError::PendingEntry`] naming the first entry that cannot be written, with its cause,
    /// and the errors of the store.
    pub fn write_pending(
        &self,
        current_base: Option<&RevisionName>,
    ) -> Result<Vec<Sequence>, JournalError> {
        let _turn = Self::lock(&self.sequencer);
        self.write_pending_in_turn(current_base, &mut HeldFileWait::default())
    }

    /// Writes what is pending as [`Journal::write_pending`] does, without waiting for a program that holds a file.
    ///
    /// For a writer that comes back on its own, such as the tick of a session.
    ///
    /// # Errors
    ///
    /// [`JournalError::StillPending`] naming the first entry that cannot be written, with its cause,
    /// and the errors of the store.
    pub fn write_pending_if_free(
        &self,
        current_base: Option<&RevisionName>,
    ) -> Result<Vec<Sequence>, JournalError> {
        let _turn = Self::lock(&self.sequencer);
        self.write_pending_in_turn(current_base, &mut HeldFileWait::spent())
            .map_err(JournalError::still_pending)
    }

    /// [`Journal::write_pending`] for a caller that holds the sequencer and waits within `wait`.
    pub(super) fn write_pending_in_turn(
        &self,
        current_base: Option<&RevisionName>,
        wait: &mut HeldFileWait,
    ) -> Result<Vec<Sequence>, JournalError> {
        let (materialized, last) = {
            let reader = self.store.read()?;
            (
                read_watermark(&reader, MATERIALIZED_KEY, &self.bounds)?,
                last_sequence(&reader, &self.bounds)?,
            )
        };
        let mut written = Vec::new();
        let mut next = materialized.next();
        while let Some(first) = next.filter(|first| *first <= last) {
            let batch = self.read_entries(first, MAX_ENTRIES_PER_READ)?;
            let Some(final_entry) = batch.last().map(JournalEntry::sequence) else {
                break;
            };
            for entry in &batch {
                let sequence = entry.sequence();
                self.check_replayable(entry, current_base, wait)
                    .and_then(|()| self.materialize(entry, wait))
                    .map_err(|source| JournalError::PendingEntry {
                        sequence,
                        source: Box::new(source).into(),
                    })?;
                self.mark_materialized(sequence)?;
                self.announce(entry);
                written.push(sequence);
            }
            next = final_entry.next();
        }
        Ok(written)
    }

    /// Tells the subscribers that `entry` is recorded and in the tree.
    pub(super) fn announce(&self, entry: &JournalEntry) {
        self.publish(
            &ChangeEvent::builder()
                .sequence(entry.sequence())
                .elements(entry.changes().iter().map(EntityChange::element).collect())
                .conflicts(
                    entry
                        .conflicts()
                        .iter()
                        .map(ConflictChange::conflict)
                        .collect(),
                )
                .manifest_changed(entry.manifest().is_some())
                .merge_reviews(
                    entry
                        .merge_reviews()
                        .iter()
                        .map(MergeReviewChange::record)
                        .collect(),
                )
                .attribution(entry.attribution().clone())
                .operation(entry.operation())
                .build(),
        );
    }
}
