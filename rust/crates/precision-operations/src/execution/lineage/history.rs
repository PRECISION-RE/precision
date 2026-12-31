use std::cmp::Reverse;
use std::collections::BTreeMap;

use precision_journal::{JournalEntry, JournalError, OperationKind, Sequence};

use super::edit_state::EditState;
use super::lineage_point::LineagePoint;
use crate::OperationError;

/// Complete immutable entries with current original-edit lineage heads.
#[derive(bon::Builder)]
pub(super) struct History {
    entries: Vec<JournalEntry>,
    points: BTreeMap<Sequence, LineagePoint>,
    heads: BTreeMap<Sequence, Sequence>,
}

impl History {
    pub(super) fn new(entries: Vec<JournalEntry>) -> Result<Self, OperationError> {
        let mut points: BTreeMap<Sequence, LineagePoint> = BTreeMap::new();
        let mut heads = BTreeMap::new();
        for entry in &entries {
            let point = match entry.operation() {
                OperationKind::Edit
                | OperationKind::ExternalImport
                | OperationKind::FormatMigration => LineagePoint::builder()
                    .original(entry.sequence())
                    .state(EditState::Active)
                    .build(),
                OperationKind::Revert { of } => {
                    let parent = points
                        .get(&of)
                        .ok_or(JournalError::NoSuchEntry { sequence: of })?;
                    LineagePoint::builder()
                        .original(parent.original)
                        .state(parent.state.inverse())
                        .build()
                }
            };
            points.insert(entry.sequence(), point);
            heads.insert(point.original, entry.sequence());
        }
        Ok(Self::builder()
            .entries(entries)
            .points(points)
            .heads(heads)
            .build())
    }

    /// The entries are in the order of their sequences.
    pub(super) fn entry(&self, sequence: Sequence) -> Result<&JournalEntry, OperationError> {
        self.entries
            .binary_search_by_key(&sequence, JournalEntry::sequence)
            .ok()
            .and_then(|position| self.entries.get(position))
            .ok_or_else(|| JournalError::NoSuchEntry { sequence }.into())
    }

    pub(super) fn undo_of(&self, original: Sequence) -> Option<Sequence> {
        let head = *self.heads.get(&original)?;
        (self.points.get(&head)?.state == EditState::Undone).then_some(head)
    }

    pub(super) fn active_head(&self, original: Sequence) -> Option<Sequence> {
        let head = *self.heads.get(&original)?;
        (self.points.get(&head)?.state == EditState::Active).then_some(head)
    }

    /// Each original edit in effect, the latest edit first, with the entry that keeps it in effect.
    pub(super) fn standing_edits(&self) -> impl Iterator<Item = (Sequence, Sequence)> {
        self.original_edits()
            .rev()
            .filter_map(|original| Some((original, self.active_head(original)?)))
    }

    /// Each original edit that is undone, the latest undo first, with that undo.
    pub(super) fn outstanding_undos(&self) -> Vec<(Sequence, Sequence)> {
        let mut undos: Vec<_> = self
            .original_edits()
            .filter_map(|original| Some((original, self.undo_of(original)?)))
            .collect();
        undos.sort_unstable_by_key(|&(_, undo)| Reverse(undo));
        undos
    }

    fn original_edits(&self) -> impl DoubleEndedIterator<Item = Sequence> {
        self.entries
            .iter()
            .filter(|entry| matches!(entry.operation(), OperationKind::Edit))
            .map(JournalEntry::sequence)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use precision_attribution::TrackingLevel;

    fn entry(number: u64, operation: OperationKind) -> JournalEntry {
        JournalEntry::builder()
            .sequence(Sequence::new(number))
            .operation(operation)
            .attribution(
                TrackingLevel::Complete.project(&precision_fixtures::human("history", "alice")),
            )
            .changes(Vec::new())
            .build()
    }

    #[test]
    fn complete_lineages_distinguish_active_edits_and_outstanding_undos() {
        let history = History::new(vec![
            entry(1, OperationKind::Edit),
            entry(2, OperationKind::Edit),
            entry(
                3,
                OperationKind::Revert {
                    of: Sequence::new(1),
                },
            ),
            entry(
                4,
                OperationKind::Revert {
                    of: Sequence::new(3),
                },
            ),
            entry(
                5,
                OperationKind::Revert {
                    of: Sequence::new(4),
                },
            ),
            entry(
                6,
                OperationKind::Revert {
                    of: Sequence::new(2),
                },
            ),
        ])
        .unwrap();
        assert_eq!(history.standing_edits().next(), None);
        assert_eq!(history.undo_of(Sequence::new(1)), Some(Sequence::new(5)));
        assert_eq!(
            history.outstanding_undos(),
            [
                (Sequence::new(2), Sequence::new(6)),
                (Sequence::new(1), Sequence::new(5))
            ]
        );
        let history = History::new(vec![
            entry(1, OperationKind::Edit),
            entry(
                2,
                OperationKind::Revert {
                    of: Sequence::new(1),
                },
            ),
            entry(
                3,
                OperationKind::Revert {
                    of: Sequence::new(2),
                },
            ),
        ])
        .unwrap();
        assert_eq!(
            history.active_head(Sequence::new(1)),
            Some(Sequence::new(3))
        );
        assert_eq!(history.outstanding_undos(), []);
        assert_eq!(
            history.standing_edits().collect::<Vec<_>>(),
            [(Sequence::new(1), Sequence::new(3))]
        );
        assert!(
            matches!(History::new(vec![entry(2, OperationKind::Revert { of: Sequence::new(1) })]), Err(OperationError::Journal(cause)) if matches!(*cause, JournalError::NoSuchEntry { sequence } if sequence == Sequence::new(1)))
        );
    }
}
