use std::error::Error;
use std::ops::{Bound, ControlFlow};

use precision_journal::constants::{MATERIALIZED_KEY, STATE_TABLE};
use precision_store::{
    CommitError, EntryVisitor, KeyValue, PrefixSuccessorQuery, ReserveError, ReservedFill,
    SnapshotRanges, SnapshotValues, StoreError, StoreRead, StoreWriter, TableInspection,
    TableMetadataVisitor, TableName, VisitOutcome,
};

use super::log::{WriteLog, record};
use super::store_write::StoreWrite;

/// The write transaction of a recording store.
#[derive(Debug)]
pub(super) struct RecordingWriter<W> {
    pub(super) inner: W,
    pub(super) log: WriteLog,
}

impl<W: StoreRead> StoreRead for RecordingWriter<W> {
    fn has_stable_read_view(&self) -> bool {
        self.inner.has_stable_read_view()
    }

    fn snapshot_ranges(&self) -> Option<&dyn SnapshotRanges> {
        self.inner.snapshot_ranges()
    }

    fn supports_prefix_successors(&self) -> bool {
        self.inner.supports_prefix_successors()
    }

    fn visit_prefix_successor(
        &self,
        table: TableName<'_>,
        prefix: &[u8],
        query: &mut dyn PrefixSuccessorQuery,
    ) -> Option<Result<VisitOutcome, StoreError>> {
        self.inner.visit_prefix_successor(table, prefix, query)
    }

    fn snapshot_values(&self) -> Option<&dyn SnapshotValues> {
        self.inner.snapshot_values()
    }

    fn exact_value_reads(&self) -> Option<&dyn SnapshotValues> {
        self.inner.exact_value_reads()
    }

    fn visit_table_metadata(
        &self,
        visitor: &mut TableMetadataVisitor<'_>,
    ) -> Result<VisitOutcome, StoreError> {
        self.inner.visit_table_metadata(visitor)
    }

    fn visit(
        &self,
        table: TableName<'_>,
        key: &[u8],
        visitor: &mut EntryVisitor<'_>,
    ) -> Result<VisitOutcome, StoreError> {
        self.inner.visit(table, key, visitor)
    }

    fn visit_range(
        &self,
        table: TableName<'_>,
        start: Bound<&[u8]>,
        end: Bound<&[u8]>,
        visitor: &mut EntryVisitor<'_>,
    ) -> Result<VisitOutcome, StoreError> {
        self.inner.visit_range(table, start, end, visitor)
    }

    fn visit_last(
        &self,
        table: TableName<'_>,
        visitor: &mut EntryVisitor<'_>,
    ) -> Result<VisitOutcome, StoreError> {
        self.inner.visit_last(table, visitor)
    }

    fn get(&self, table: TableName<'_>, key: &[u8]) -> Result<Option<Vec<u8>>, StoreError> {
        self.inner.get(table, key)
    }

    fn scan_from(
        &self,
        table: TableName<'_>,
        start: &[u8],
        limit: usize,
    ) -> Result<Vec<KeyValue>, StoreError> {
        self.inner.scan_from(table, start, limit)
    }

    fn scan_range(
        &self,
        table: TableName<'_>,
        start: &[u8],
        end: &[u8],
        limit: usize,
    ) -> Result<Vec<KeyValue>, StoreError> {
        self.inner.scan_range(table, start, end, limit)
    }

    fn last(&self, table: TableName<'_>) -> Result<Option<KeyValue>, StoreError> {
        self.inner.last(table)
    }

    fn inspect_table(&self, table: TableName<'_>) -> Result<TableInspection, StoreError> {
        self.inner.inspect_table(table)
    }
}

impl<W: StoreWriter> StoreWriter for RecordingWriter<W> {
    fn put(&mut self, table: TableName<'_>, key: &[u8], value: &[u8]) -> Result<(), StoreError> {
        let write = if table == STATE_TABLE && key == MATERIALIZED_KEY {
            StoreWrite::Materialized
        } else {
            StoreWrite::Put(table.as_str().to_owned())
        };
        record(&self.log, write);
        self.inner.put(table, key, value)
    }

    fn delete(&mut self, table: TableName<'_>, key: &[u8]) -> Result<(), StoreError> {
        record(&self.log, StoreWrite::Delete(table.as_str().to_owned()));
        self.inner.delete(table, key)
    }

    fn drop_table(&mut self, table: TableName<'_>) -> Result<(), StoreError> {
        record(&self.log, StoreWrite::Drop(table.as_str().to_owned()));
        self.inner.drop_table(table)
    }

    fn reserve<E: Error + 'static>(
        &mut self,
        table: TableName<'_>,
        key: &[u8],
        length: usize,
        emit: impl FnOnce(&mut ReservedFill<'_>) -> Result<ControlFlow<()>, E>,
    ) -> Result<ControlFlow<()>, ReserveError<E>> {
        record(&self.log, StoreWrite::Put(table.as_str().to_owned()));
        self.inner.reserve(table, key, length, emit)
    }

    fn commit(self) -> Result<(), CommitError> {
        self.inner.commit()?;
        record(&self.log, StoreWrite::Commit);
        Ok(())
    }
}
