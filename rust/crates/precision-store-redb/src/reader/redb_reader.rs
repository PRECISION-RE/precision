use precision_store::{
    CommittedSnapshot, KeyValue, PrefixSuccessorQuery, SnapshotEntries, SnapshotEntryQuery,
    SnapshotKeySource, SnapshotRange, SnapshotRanges, SnapshotRowShape, SnapshotValues, StoreError,
    StoreRead, TableInspection, TableName, VisitOutcome,
};
use redb::{AccessGuard, Range, ReadTransaction};
use std::ops::{Bound, ControlFlow};

use crate::access::{ReadAccess, backend, definition, empty_range};

/// Snapshot of the latest committed state when this reader was taken.
#[derive(Debug)]
pub struct RedbReader {
    transaction: ReadTransaction,
    snapshot: Option<CommittedSnapshot>,
}

impl RedbReader {
    pub(crate) const fn new(
        transaction: ReadTransaction,
        snapshot: Option<CommittedSnapshot>,
    ) -> Self {
        Self {
            transaction,
            snapshot,
        }
    }
}

impl StoreRead for RedbReader {
    fn committed_snapshot(&self) -> Option<&CommittedSnapshot> {
        self.snapshot.as_ref()
    }

    fn has_stable_read_view(&self) -> bool {
        true
    }

    fn snapshot_ranges(&self) -> Option<&dyn SnapshotRanges> {
        Some(self)
    }

    fn supports_prefix_successors(&self) -> bool {
        true
    }

    fn snapshot_values(&self) -> Option<&dyn SnapshotValues> {
        Some(self)
    }

    fn visit(
        &self,
        table: TableName<'_>,
        key: &[u8],
        visitor: &mut precision_store::EntryVisitor<'_>,
    ) -> Result<VisitOutcome, StoreError> {
        ReadAccess::Snapshot(&self.transaction).visit(table, key, visitor)
    }

    fn visit_range(
        &self,
        table: TableName<'_>,
        start: Bound<&[u8]>,
        end: Bound<&[u8]>,
        visitor: &mut precision_store::EntryVisitor<'_>,
    ) -> Result<VisitOutcome, StoreError> {
        ReadAccess::Snapshot(&self.transaction).visit_range(table, start, end, visitor)
    }

    fn visit_last(
        &self,
        table: TableName<'_>,
        visitor: &mut precision_store::EntryVisitor<'_>,
    ) -> Result<VisitOutcome, StoreError> {
        ReadAccess::Snapshot(&self.transaction).visit_last(table, visitor)
    }

    fn get(&self, table: TableName<'_>, key: &[u8]) -> Result<Option<Vec<u8>>, StoreError> {
        ReadAccess::Snapshot(&self.transaction).get(table, key)
    }

    fn scan_from(
        &self,
        table: TableName<'_>,
        start: &[u8],
        limit: usize,
    ) -> Result<Vec<KeyValue>, StoreError> {
        ReadAccess::Snapshot(&self.transaction).scan_from(table, start, limit)
    }

    fn scan_range(
        &self,
        table: TableName<'_>,
        start: &[u8],
        end: &[u8],
        limit: usize,
    ) -> Result<Vec<KeyValue>, StoreError> {
        ReadAccess::Snapshot(&self.transaction).scan_range(table, start, end, limit)
    }

    fn last(&self, table: TableName<'_>) -> Result<Option<KeyValue>, StoreError> {
        ReadAccess::Snapshot(&self.transaction).last(table)
    }

    fn inspect_table(&self, table: TableName<'_>) -> Result<TableInspection, StoreError> {
        ReadAccess::Snapshot(&self.transaction).inspect_table(table)
    }

    fn visit_table_metadata(
        &self,
        visitor: &mut precision_store::TableMetadataVisitor<'_>,
    ) -> Result<VisitOutcome, StoreError> {
        ReadAccess::Snapshot(&self.transaction).visit_table_metadata(visitor)
    }
    fn visit_prefix_successor(
        &self,
        table: TableName<'_>,
        prefix: &[u8],
        query: &mut dyn PrefixSuccessorQuery,
    ) -> Option<Result<VisitOutcome, StoreError>> {
        Some(ReadAccess::Snapshot(&self.transaction).visit_prefix_successor(table, prefix, query))
    }
}

impl SnapshotValues for RedbReader {
    fn entries(&self) -> Option<&dyn SnapshotEntries> {
        Some(self)
    }

    fn visit_value(
        &self,
        table: TableName<'_>,
        key: &[u8],
        visitor: &mut dyn FnMut(&[u8]),
    ) -> Result<(), StoreError> {
        ReadAccess::Snapshot(&self.transaction)
            .visit(table, key, &mut |_, value| {
                visitor(value);
                ControlFlow::Continue(())
            })
            .map(|_| ())
    }

    fn visit_value_with_key(
        &self,
        table: TableName<'_>,
        keys: &mut SnapshotKeySource<'_>,
        visitor: &mut dyn FnMut(&[u8]),
    ) -> Result<(), StoreError> {
        ReadAccess::Snapshot(&self.transaction).visit_value_with_key(table, keys, visitor)
    }
}

impl SnapshotEntries for RedbReader {
    fn visit_entry_with_key(
        &self,
        table: TableName<'_>,
        query: &mut dyn SnapshotEntryQuery,
    ) -> Result<(), StoreError> {
        ReadAccess::Snapshot(&self.transaction).visit_entry_with_key(table, query)
    }
}

impl SnapshotRanges for RedbReader {
    fn range_shapes(
        &self,
        table: TableName<'_>,
        start: Bound<&[u8]>,
        end: Bound<&[u8]>,
    ) -> Result<Option<Box<dyn SnapshotRange + '_>>, StoreError> {
        let definition = definition(table);
        // Check borrowed metadata first. Opening an owned redb table may copy
        // its type names. In this snapshot they have already been matched to
        // the fixed byte schema before the engine creates its cursor.
        if self
            .transaction
            .with_existing_table(definition, |_| ())
            .map_err(backend)?
            .is_none()
            || empty_range(start, end)
        {
            return Ok(None);
        }
        let opened = self.transaction.open_table(definition).map_err(backend)?;
        let range = opened.range::<&[u8]>((start, end)).map_err(backend)?;
        Ok(Some(Box::new(RedbSnapshotRange { key: None, range })))
    }
}

/// A single engine cursor owns the pages it traverses. It borrows both adjacent
/// keys briefly to establish their group without a copied key in the caller.
struct RedbSnapshotRange {
    key: Option<AccessGuard<'static, &'static [u8]>>,
    range: Range<'static, &'static [u8], &'static [u8]>,
}

impl RedbSnapshotRange {
    fn next_row<'row, Row>(
        &'row mut self,
        group_prefix_len: usize,
        select: impl FnOnce(&'row [u8], bool, AccessGuard<'static, &'static [u8]>) -> Row,
    ) -> Result<Option<Row>, StoreError> {
        let previous = self.key.take();
        let Some((key, value)) = self.range.next().transpose().map_err(backend)? else {
            return Ok(None);
        };
        let current_prefix = key.value().get(..group_prefix_len);
        let continued_group = previous
            .as_ref()
            .and_then(|previous| previous.value().get(..group_prefix_len))
            .is_some_and(|previous| current_prefix == Some(previous));
        drop(previous);
        let key = self.key.insert(key);
        Ok(Some(select(key.value(), continued_group, value)))
    }
}

impl SnapshotRange for RedbSnapshotRange {
    fn has_compact_grouped_keys(&self) -> bool {
        true
    }

    fn next_grouped_key(
        &mut self,
        group_prefix_len: usize,
    ) -> Result<Option<(&[u8], bool)>, StoreError> {
        self.next_row(group_prefix_len, |key, continued, _| (key, continued))
    }

    fn next_shape(
        &mut self,
        group_prefix_len: usize,
    ) -> Result<Option<SnapshotRowShape<'_>>, StoreError> {
        self.next_row(group_prefix_len, |key, continued_group, value| {
            SnapshotRowShape {
                key,
                value_len: value.value().len(),
                continued_group,
            }
        })
    }
}
