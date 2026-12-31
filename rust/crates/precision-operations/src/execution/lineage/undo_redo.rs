use std::collections::BTreeSet;
use std::ops::ControlFlow;

use precision_attribution::AttributionRecord;
use precision_claims::{Claim, ClaimId};
use precision_journal::{JournalEntry, OperationKind, Sequence};
use precision_store::Store;
use precision_version_control::VersionControl;

use super::history::History;
use super::reverter::Reverter;
use super::unfound::Unfound;
use crate::Operations;
use crate::constants::JOURNAL_PAGE;
use crate::error::OperationError;
use crate::results::ChangeReceipt;

impl<S: Store, V: VersionControl> Operations<S, V> {
    /// Undoes a change, as a new entry attributed to `who`.
    /// A nested source stop returns `ControlFlow::Break` without a receipt.
    ///
    /// Without `target` the most recent active original edit the caller may undo is undone.
    /// A human may undo any entry.
    /// Another origin may undo an edit it owns, as a retraction does, when no other reverted it last.
    /// It does not undo the load of an input on which claims of others stand.
    ///
    /// # Errors
    ///
    /// Typed refusal for missing, non-edit or already undone targets.
    /// [`OperationError::EntryNotOwned`], [`OperationError::RevertNotOwned`] and [`OperationError::InputInUse`] for
    /// a target the caller may not undo.
    /// Without a target, [`OperationError::NothingToUndo`], [`OperationError::NoOwnedEditToUndo`],
    /// [`OperationError::OwnEditNotUndoable`] or [`OperationError::InputInUse`].
    /// Journal postimage conflicts and storage failures remain typed.
    pub fn undo(
        &self,
        target: Option<Sequence>,
        who: &AttributionRecord,
    ) -> Result<ControlFlow<(), ChangeReceipt>, OperationError> {
        if super::super::projection_entry::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let reverter = Reverter::new(who, self.tracked(who))?;
        self.revert_chosen(who, || self.undo_target(&reverter, target))
    }

    /// Redoes a change that was undone, as a new entry attributed to `who`.
    /// A nested source stop returns `ControlFlow::Break` without a receipt.
    ///
    /// `target` names an original edit currently undone.
    /// Without it, the most recent outstanding undo the caller may redo is redone.
    /// A human may redo any entry.
    /// Another origin may redo an undo it made of an edit it owns, as a retraction does.
    ///
    /// # Errors
    ///
    /// [`OperationError::NotRedoable`] for an original edit currently active or invalid.
    /// [`OperationError::EntryNotOwned`] and [`OperationError::RevertNotOwned`] for a target the caller may not redo.
    /// Without a target, [`OperationError::NothingToRedo`], [`OperationError::NoOwnedUndoToRedo`] or
    /// [`OperationError::OwnUndoNotRedoable`].
    /// Journal postimage conflicts and storage failures remain typed.
    pub fn redo(
        &self,
        target: Option<Sequence>,
        who: &AttributionRecord,
    ) -> Result<ControlFlow<(), ChangeReceipt>, OperationError> {
        if super::super::projection_entry::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let reverter = Reverter::new(who, self.tracked(who))?;
        self.revert_chosen(who, || self.redo_target(&reverter, target))
    }

    /// The entry that an undo of `named` reverts for `reverter`.
    fn undo_target(
        &self,
        reverter: &Reverter,
        named: Option<Sequence>,
    ) -> Result<Sequence, OperationError> {
        let history = self.history()?;
        let files = || self.project.journal().entities();
        let Some(sequence) = named else {
            return reverter
                .search(&history, history.standing_edits(), &files)?
                .map_err(Unfound::of_undo);
        };
        let entry = history.entry(sequence)?;
        if !matches!(entry.operation(), OperationKind::Edit) {
            return Err(OperationError::NotUndoable { sequence });
        }
        let head = history
            .active_head(sequence)
            .ok_or(OperationError::AlreadyUndone { sequence })?;
        reverter.require_entry(entry)?;
        match reverter.hold(&history, sequence, head, &files)? {
            Some(hold) => Err(hold.named(sequence)),
            None => Ok(head),
        }
    }

    /// The undo that a redo of `named` reverts for `reverter`.
    fn redo_target(
        &self,
        reverter: &Reverter,
        named: Option<Sequence>,
    ) -> Result<Sequence, OperationError> {
        let history = self.history()?;
        let files = || self.project.journal().entities();
        let Some(sequence) = named else {
            return reverter
                .search(&history, history.outstanding_undos(), &files)?
                .map_err(Unfound::of_redo);
        };
        let Ok(entry) = history.entry(sequence) else {
            return Err(OperationError::NotRedoable { sequence });
        };
        if !matches!(entry.operation(), OperationKind::Edit) {
            return Err(OperationError::NotRedoable { sequence });
        }
        let undo = history
            .undo_of(sequence)
            .ok_or(OperationError::NotRedoable { sequence })?;
        reverter.require_entry(entry)?;
        match reverter.hold(&history, sequence, undo, &files)? {
            Some(hold) => Err(hold.named(sequence)),
            None => Ok(undo),
        }
    }

    /// Appends the inverse of the entry `choose` names and reports the claim it concerns.
    /// `choose` judges the journal under the lock that makes the revert, and changes nothing.
    fn revert_chosen(
        &self,
        who: &AttributionRecord,
        choose: impl FnOnce() -> Result<Sequence, OperationError>,
    ) -> Result<ControlFlow<(), ChangeReceipt>, OperationError> {
        let mut claim = None;
        let reverted = self.project.revert_chosen(self.tracked(who), || {
            let target = choose()?;
            claim = self.claim_of(target)?;
            Ok::<_, OperationError>(target)
        })??;
        let ControlFlow::Continue(outcome) = reverted else {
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
