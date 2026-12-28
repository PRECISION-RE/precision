use std::collections::BTreeSet;
use std::ops::ControlFlow;

use precision_attribution::AttributionRecord;
use precision_claims::{Claim, ClaimId};
use precision_journal::{JournalEntry, OperationKind, Sequence};
use precision_store::Store;
use precision_version_control::VersionControl;

use super::history::History;
use crate::Operations;
use crate::constants::JOURNAL_PAGE;
use crate::error::OperationError;
use crate::results::ChangeReceipt;

impl<S: Store, V: VersionControl> Operations<S, V> {
    /// Undoes a change, as a new entry attributed to `who`.
    /// A nested source stop returns `ControlFlow::Break` without a receipt.
    ///
    /// Without `target` the most recent active original edit is undone.
    ///
    /// # Errors
    ///
    /// Typed refusal for missing, non-edit or already undone targets.
    /// Journal postimage conflicts and storage failures remain typed.
    pub fn undo(
        &self,
        target: Option<Sequence>,
        who: &AttributionRecord,
    ) -> Result<ControlFlow<(), ChangeReceipt>, OperationError> {
        if super::super::projection_entry::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let history = self.history()?;
        let target = match target {
            Some(sequence) => {
                let entry = history.entry(sequence)?;
                if !matches!(entry.operation(), OperationKind::Edit) {
                    return Err(OperationError::NotUndoable { sequence });
                }
                history
                    .active_head(sequence)
                    .ok_or(OperationError::AlreadyUndone { sequence })?
            }
            None => history
                .latest_active_edit()
                .ok_or(OperationError::NothingToUndo)?,
        };
        self.revert_entry(target, who)
    }

    /// Redoes a change that was undone, as a new entry attributed to `who`.
    /// A nested source stop returns `ControlFlow::Break` without a receipt.
    ///
    /// `target` names an original edit currently undone.
    /// Without it, the most recent outstanding undo is redone.
    ///
    /// # Errors
    ///
    /// [`OperationError::NothingToRedo`] when no undo remains.
    /// [`OperationError::NotRedoable`] for an original edit currently active or invalid.
    /// Journal postimage conflicts and storage failures remain typed.
    pub fn redo(
        &self,
        target: Option<Sequence>,
        who: &AttributionRecord,
    ) -> Result<ControlFlow<(), ChangeReceipt>, OperationError> {
        if super::super::projection_entry::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let history = self.history()?;
        let undo = match target {
            Some(sequence) => {
                if !history
                    .entry(sequence)
                    .is_ok_and(|entry| matches!(entry.operation(), OperationKind::Edit))
                {
                    return Err(OperationError::NotRedoable { sequence });
                }
                history
                    .undo_of(sequence)
                    .ok_or(OperationError::NotRedoable { sequence })?
            }
            None => history.latest_undo().ok_or(OperationError::NothingToRedo)?,
        };
        self.revert_entry(undo, who)
    }

    /// Appends the inverse of the entry `target` and reports the claim it concerns.
    fn revert_entry(
        &self,
        target: Sequence,
        who: &AttributionRecord,
    ) -> Result<ControlFlow<(), ChangeReceipt>, OperationError> {
        let claim = self.claim_of(target)?;
        let ControlFlow::Continue(outcome) = self.project.revert(target, self.tracked(who))? else {
            return Ok(ControlFlow::Break(()));
        };
        self.change_receipt(claim, outcome)
            .map(ControlFlow::Continue)
    }

    /// The first claim the entry added, or failing that the first it retracted.
    fn claim_of(&self, sequence: Sequence) -> Result<Option<ClaimId>, OperationError> {
        let Some(entry) = self.project.journal().entry(sequence)? else {
            return Ok(None);
        };
        let ids =
            |claims: Vec<Claim>| -> BTreeSet<ClaimId> { claims.iter().map(Claim::id).collect() };
        let mut added = BTreeSet::new();
        let mut changed = BTreeSet::new();
        for change in entry.changes() {
            let before = ids(change.before_file()?.claims().to_vec());
            let after = ids(change.after_file()?.claims().to_vec());
            added.extend(after.difference(&before).copied());
            changed.extend(before.symmetric_difference(&after).copied());
        }
        Ok(added.first().or_else(|| changed.first()).copied())
    }

    /// Complete journal history reconstructed into effective original-edit lineages.
    fn history(&self) -> Result<History, OperationError> {
        let journal = self.project.journal();
        let mut entries = Vec::new();
        let mut next = Sequence::new(1);
        loop {
            let page = journal.entries_from(next, JOURNAL_PAGE)?;
            let Some(last) = page.last().map(JournalEntry::sequence) else {
                break;
            };
            entries.extend(page);
            match last.next() {
                Some(following) => next = following,
                None => break,
            }
        }
        History::new(entries)
    }
}
