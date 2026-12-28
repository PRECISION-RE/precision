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

    pub(super) fn entry(&self, sequence: Sequence) -> Result<&JournalEntry, OperationError> {
        self.entries
            .iter()
            .find(|entry| entry.sequence() == sequence)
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

    pub(super) fn latest_active_edit(&self) -> Option<Sequence> {
        self.entries
            .iter()
            .rev()
            .filter(|entry| matches!(entry.operation(), OperationKind::Edit))
            .find_map(|entry| self.active_head(entry.sequence()))
    }

    pub(super) fn latest_undo(&self) -> Option<Sequence> {
        self.entries
            .iter()
            .filter(|entry| matches!(entry.operation(), OperationKind::Edit))
            .filter_map(|entry| self.undo_of(entry.sequence()))
            .max()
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
        assert_eq!(history.latest_active_edit(), None);
        assert_eq!(history.undo_of(Sequence::new(1)), Some(Sequence::new(5)));
        assert_eq!(history.latest_undo(), Some(Sequence::new(6)));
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
        assert_eq!(history.latest_undo(), None);
        assert!(
            matches!(History::new(vec![entry(2, OperationKind::Revert { of: Sequence::new(1) })]), Err(OperationError::Journal(cause)) if matches!(*cause, JournalError::NoSuchEntry { sequence } if sequence == Sequence::new(1)))
        );
    }
}
