use std::ops::{Bound, ControlFlow};

use precision_store::{
    EntryVisitor, KeyValue, PrefixSuccessorQuery, SnapshotEntryQuery, SnapshotKeySource,
    StoreError, TableInspection, TableMetadataVisitor, TableName, VisitOutcome,
};
use redb::{
    ReadTransaction, ReadableTable, ReadableTableMetadata, ScopedTable, TableMetadataError,
    WriteTransaction,
};

use super::byte_table::Bytes;
use super::metadata::EngineMetadata;
use super::{backend, definition, get_in, last_in, range_in, scan_in};
use super::{visit_in, visit_last_in, visit_range_in};

/// One scoped entrance shared by snapshot and current-writer reads.
pub(crate) enum ReadAccess<'transaction> {
    Snapshot(&'transaction ReadTransaction),
    Writer(&'transaction mut WriteTransaction),
}

impl ReadAccess<'_> {
    fn with_table<R>(
        self,
        table: TableName<'_>,
        inspect: impl for<'table> FnOnce(ScopedTable<'table, Bytes, Bytes>) -> R,
    ) -> Result<Option<R>, TableMetadataError> {
        match self {
            Self::Snapshot(transaction) => {
                transaction.with_existing_table(definition(table), inspect)
            }
            Self::Writer(transaction) => {
                transaction.with_existing_table(definition(table), inspect)
            }
        }
    }

    fn read<R>(
        self,
        table: TableName<'_>,
        absent: R,
        inspect: impl for<'table> FnOnce(ScopedTable<'table, Bytes, Bytes>) -> Result<R, StoreError>,
    ) -> Result<R, StoreError> {
        self.with_table(table, inspect)
            .map_err(backend)?
            .unwrap_or(Ok(absent))
    }

    pub(crate) fn visit(
        self,
        table: TableName<'_>,
        key: &[u8],
        visitor: &mut EntryVisitor<'_>,
    ) -> Result<VisitOutcome, StoreError> {
        self.read(table, VisitOutcome::Absent, |opened| {
            visit_in(&opened, key, visitor)
        })
    }

    pub(crate) fn visit_range(
        self,
        table: TableName<'_>,
        start: Bound<&[u8]>,
        end: Bound<&[u8]>,
        visitor: &mut EntryVisitor<'_>,
    ) -> Result<VisitOutcome, StoreError> {
        self.read(table, VisitOutcome::Exhausted, |opened| {
            visit_range_in(&opened, start, end, visitor)
        })
    }

    pub(crate) fn visit_value_with_key(
        self,
        table: TableName<'_>,
        keys: &mut SnapshotKeySource<'_>,
        visitor: &mut dyn FnMut(&[u8]),
    ) -> Result<(), StoreError> {
        self.read(table, (), |opened| {
            let mut first = None;
            keys(&mut |key| {
                if first.is_none() {
                    first = Some(opened.get(key).map_err(backend));
                }
            });
            if let Some(value) = first.transpose()?.flatten() {
                visitor(value.value());
            }
            Ok(())
        })
    }

    pub(crate) fn visit_entry_with_key(
        self,
        table: TableName<'_>,
        query: &mut dyn SnapshotEntryQuery,
    ) -> Result<(), StoreError> {
        self.read(table, (), |opened| {
            let mut first = None;
            query.with_key(&mut |requested| {
                if first.is_none() {
                    first = Some((|| {
                        let mut cursor = opened
                            .lower_bound(Bound::Included(requested))
                            .map_err(backend)?;
                        let exact = cursor
                            .peek_next()
                            .map_err(backend)?
                            .is_some_and(|(key, _)| key.value() == requested);
                        Ok::<_, StoreError>(exact.then_some(cursor))
                    })());
                }
            });
            if let Some(mut cursor) = first.transpose()?.flatten()
                && let Some((key, value)) = cursor.peek_next().map_err(backend)?
            {
                query.found(key.value(), value.value());
            }
            Ok(())
        })
    }

    pub(crate) fn visit_prefix_successor(
        self,
        table: TableName<'_>,
        prefix: &[u8],
        query: &mut dyn PrefixSuccessorQuery,
    ) -> Result<VisitOutcome, StoreError> {
        self.read(table, VisitOutcome::Exhausted, |opened| {
            let mut cursor = {
                let start = match query.previous_key() {
                    Some(previous) if previous.starts_with(prefix) => Bound::Excluded(previous),
                    Some(previous) if previous >= prefix => return Ok(VisitOutcome::Exhausted),
                    _ => Bound::Included(prefix),
                };
                opened.lower_bound(start).map_err(backend)?
            };
            let Some((key, value)) = cursor.peek_next().map_err(backend)? else {
                return Ok(VisitOutcome::Exhausted);
            };
            let key = key.value();
            if !key.starts_with(prefix) {
                return Ok(VisitOutcome::Exhausted);
            }
            query.found(key, value.value());
            Ok(VisitOutcome::Stopped)
        })
    }

    pub(crate) fn visit_last(
        self,
        table: TableName<'_>,
        visitor: &mut EntryVisitor<'_>,
    ) -> Result<VisitOutcome, StoreError> {
        self.read(table, VisitOutcome::Absent, |opened| {
            visit_last_in(&opened, visitor)
        })
    }

    pub(crate) fn get(
        self,
        table: TableName<'_>,
        key: &[u8],
    ) -> Result<Option<Vec<u8>>, StoreError> {
        self.read(table, None, |opened| get_in(&opened, key))
    }

    pub(crate) fn scan_from(
        self,
        table: TableName<'_>,
        start: &[u8],
        limit: usize,
    ) -> Result<Vec<KeyValue>, StoreError> {
        self.read(table, Vec::new(), |opened| scan_in(&opened, start, limit))
    }

    pub(crate) fn scan_range(
        self,
        table: TableName<'_>,
        start: &[u8],
        end: &[u8],
        limit: usize,
    ) -> Result<Vec<KeyValue>, StoreError> {
        self.read(table, Vec::new(), |opened| {
            range_in(&opened, start, end, limit)
        })
    }

    pub(crate) fn last(self, table: TableName<'_>) -> Result<Option<KeyValue>, StoreError> {
        self.read(table, None, |opened| last_in(&opened))
    }

    pub(crate) fn inspect_table(self, table: TableName<'_>) -> Result<TableInspection, StoreError> {
        match self.with_table(table, |opened| opened.is_empty()) {
            Ok(None) => Ok(TableInspection::Missing),
            Ok(Some(Ok(true))) => Ok(TableInspection::Empty),
            Ok(Some(Ok(false))) => Ok(TableInspection::Populated),
            Ok(Some(Err(source))) => Err(backend(source)),
            Err(
                TableMetadataError::KindMismatch { .. }
                | TableMetadataError::KeyTypeMismatch
                | TableMetadataError::ValueTypeMismatch
                | TableMetadataError::KeyWidthMismatch { .. }
                | TableMetadataError::ValueWidthMismatch { .. }
                | TableMetadataError::AlignmentMismatch { .. },
            ) => Ok(TableInspection::Mismatched),
            Err(source) => Err(backend(source)),
        }
    }

    pub(crate) fn visit_table_metadata(
        self,
        visitor: &mut TableMetadataVisitor<'_>,
    ) -> Result<VisitOutcome, StoreError> {
        let mut inspect = |raw: redb::RawTableMetadata<'_>| visitor(&EngineMetadata::new(raw));
        let outcome = match self {
            Self::Snapshot(transaction) => transaction.visit_table_metadata(&mut inspect),
            Self::Writer(transaction) => transaction.visit_table_metadata(&mut inspect),
        }
        .map_err(backend)?;
        Ok(match outcome {
            ControlFlow::Continue(()) => VisitOutcome::Exhausted,
            ControlFlow::Break(()) => VisitOutcome::Stopped,
        })
    }
}
