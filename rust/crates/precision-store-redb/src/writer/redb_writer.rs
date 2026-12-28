use std::fmt;
use std::ops::Bound;
use std::sync::{Arc, Mutex, MutexGuard, TryLockError};

use precision_store::{
    CommitError, KeyValue, PrefixSuccessorQuery, ReserveError, ReservedFill, SnapshotKeySource,
    SnapshotValues, StoreError, StoreRead, StoreWriter, TableInspection, TableName, VisitOutcome,
};
use redb::{TableError, WriteTransaction};

use super::WriterTransaction;
use crate::access::{ReadAccess, backend, definition, multimap_definition};
use crate::store::CommitState;

/// Exclusive writer whose reads inspect current staged roots without creating tables.
///
/// A callback unwind poisons the transaction entrance permanently.
/// Dropping a poisoned writer rolls back; committing it refuses before engine commit.
pub struct RedbWriter {
    transaction: Mutex<WriterTransaction>,
    commits: Arc<CommitState>,
}

impl fmt::Debug for RedbWriter {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("RedbWriter").finish_non_exhaustive()
    }
}

impl RedbWriter {
    pub(crate) const fn new(transaction: WriteTransaction, commits: Arc<CommitState>) -> Self {
        Self {
            transaction: Mutex::new(WriterTransaction {
                transaction,
                reservation_incomplete: false,
            }),
            commits,
        }
    }

    /// Returns the allocated base page count and the size of each page in bytes.
    ///
    /// The count includes pages held by older readers. Redb can read pages while collecting statistics.
    ///
    /// # Errors
    /// A transaction entrance or native statistics failure.
    #[cfg(feature = "native-storage-measurements")]
    pub fn native_page_usage(&self) -> Result<(u64, usize), StoreError> {
        self.entrance()?
            .transaction
            .stats()
            .map(|stats| (stats.allocated_pages(), stats.page_size()))
            .map_err(backend)
    }

    fn entrance(&self) -> Result<MutexGuard<'_, WriterTransaction>, StoreError> {
        match self.transaction.try_lock() {
            Ok(guard) => Ok(guard),
            Err(TryLockError::WouldBlock) => Err(StoreError::Busy),
            Err(TryLockError::Poisoned(_)) => Err(StoreError::TransactionLockPoisoned),
        }
    }
}

impl StoreRead for RedbWriter {
    fn has_stable_read_view(&self) -> bool {
        true
    }

    fn supports_prefix_successors(&self) -> bool {
        true
    }

    fn exact_value_reads(&self) -> Option<&dyn SnapshotValues> {
        Some(self)
    }

    fn visit(
        &self,
        table: TableName<'_>,
        key: &[u8],
        visitor: &mut precision_store::EntryVisitor<'_>,
    ) -> Result<VisitOutcome, StoreError> {
        let mut entrance = self.entrance()?;
        ReadAccess::Writer(&mut entrance.transaction).visit(table, key, visitor)
    }

    fn visit_range(
        &self,
        table: TableName<'_>,
        start: Bound<&[u8]>,
        end: Bound<&[u8]>,
        visitor: &mut precision_store::EntryVisitor<'_>,
    ) -> Result<VisitOutcome, StoreError> {
        let mut entrance = self.entrance()?;
        ReadAccess::Writer(&mut entrance.transaction).visit_range(table, start, end, visitor)
    }

    fn visit_last(
        &self,
        table: TableName<'_>,
        visitor: &mut precision_store::EntryVisitor<'_>,
    ) -> Result<VisitOutcome, StoreError> {
        let mut entrance = self.entrance()?;
        ReadAccess::Writer(&mut entrance.transaction).visit_last(table, visitor)
    }

    fn get(&self, table: TableName<'_>, key: &[u8]) -> Result<Option<Vec<u8>>, StoreError> {
        let mut entrance = self.entrance()?;
        ReadAccess::Writer(&mut entrance.transaction).get(table, key)
    }

    fn scan_from(
        &self,
        table: TableName<'_>,
        start: &[u8],
        limit: usize,
    ) -> Result<Vec<KeyValue>, StoreError> {
        let mut entrance = self.entrance()?;
        ReadAccess::Writer(&mut entrance.transaction).scan_from(table, start, limit)
    }

    fn scan_range(
        &self,
        table: TableName<'_>,
        start: &[u8],
        end: &[u8],
        limit: usize,
    ) -> Result<Vec<KeyValue>, StoreError> {
        let mut entrance = self.entrance()?;
        ReadAccess::Writer(&mut entrance.transaction).scan_range(table, start, end, limit)
    }

    fn last(&self, table: TableName<'_>) -> Result<Option<KeyValue>, StoreError> {
        let mut entrance = self.entrance()?;
        ReadAccess::Writer(&mut entrance.transaction).last(table)
    }

    fn inspect_table(&self, table: TableName<'_>) -> Result<TableInspection, StoreError> {
        let mut entrance = self.entrance()?;
        ReadAccess::Writer(&mut entrance.transaction).inspect_table(table)
    }

    fn visit_table_metadata(
        &self,
        visitor: &mut precision_store::TableMetadataVisitor<'_>,
    ) -> Result<VisitOutcome, StoreError> {
        let mut entrance = self.entrance()?;
        ReadAccess::Writer(&mut entrance.transaction).visit_table_metadata(visitor)
    }
    fn visit_prefix_successor(
        &self,
        table: TableName<'_>,
        prefix: &[u8],
        query: &mut dyn PrefixSuccessorQuery,
    ) -> Option<Result<VisitOutcome, StoreError>> {
        Some(self.entrance().and_then(|mut entrance| {
            ReadAccess::Writer(&mut entrance.transaction)
                .visit_prefix_successor(table, prefix, query)
        }))
    }
}

impl SnapshotValues for RedbWriter {
    fn visit_value_with_key(
        &self,
        table: TableName<'_>,
        keys: &mut SnapshotKeySource<'_>,
        visitor: &mut dyn FnMut(&[u8]),
    ) -> Result<(), StoreError> {
        let mut entrance = self.entrance()?;
        ReadAccess::Writer(&mut entrance.transaction).visit_value_with_key(table, keys, visitor)
    }
}

impl StoreWriter for RedbWriter {
    fn put(&mut self, table: TableName<'_>, key: &[u8], value: &[u8]) -> Result<(), StoreError> {
        let entrance = self.entrance()?;
        let mut opened = entrance
            .transaction
            .open_table(definition(table))
            .map_err(backend)?;
        opened.insert(key, value).map_err(backend)?;
        Ok(())
    }

    fn delete(&mut self, table: TableName<'_>, key: &[u8]) -> Result<(), StoreError> {
        let entrance = self.entrance()?;
        let mut opened = entrance
            .transaction
            .open_table(definition(table))
            .map_err(backend)?;
        opened.remove(key).map_err(backend)?;
        Ok(())
    }

    fn drop_table(&mut self, table: TableName<'_>) -> Result<(), StoreError> {
        let entrance = self.entrance()?;
        // The engine deletes a table by its name alone, so a table of other key and value types goes too; a table of
        // the multimap kind is deleted through its own call.
        match entrance.transaction.delete_table(definition(table)) {
            Ok(_) => Ok(()),
            Err(TableError::TableIsMultimap(_)) => entrance
                .transaction
                .delete_multimap_table(multimap_definition(table))
                .map(|_| ())
                .map_err(backend),
            Err(other) => Err(backend(other)),
        }
    }

    fn reserve<E: std::error::Error + 'static>(
        &mut self,
        table: TableName<'_>,
        key: &[u8],
        length: usize,
        emit: impl FnOnce(&mut ReservedFill<'_>) -> Result<std::ops::ControlFlow<()>, E>,
    ) -> Result<std::ops::ControlFlow<()>, ReserveError<E>> {
        let mut entrance = self.entrance()?;
        let WriterTransaction {
            transaction,
            reservation_incomplete,
        } = &mut *entrance;
        let mut opened = transaction.open_table(definition(table)).map_err(backend)?;
        // An incomplete reservation remains refused through every later reservation.
        let earlier_incomplete = *reservation_incomplete;
        *reservation_incomplete = true;
        let mut reservation = opened.insert_reserve(key, length).map_err(backend)?;
        let mut fill = ReservedFill::new(reservation.as_mut());
        let emitted = emit(&mut fill);
        if fill.settle(emitted)?.is_break() {
            return Ok(std::ops::ControlFlow::Break(()));
        }
        *reservation_incomplete = earlier_incomplete;
        Ok(std::ops::ControlFlow::Continue(()))
    }

    fn commit(self) -> Result<(), CommitError> {
        let Self {
            transaction,
            commits,
        } = self;
        let entrance = match transaction.into_inner() {
            Ok(entrance) => entrance,
            Err(poisoned) => {
                drop(poisoned.into_inner());
                return Err(CommitError::TransactionLockPoisoned);
            }
        };
        if entrance.reservation_incomplete {
            drop(entrance);
            return Err(CommitError::IncompleteReservation);
        }
        commits.commit(entrance.transaction)
    }
}
#[cfg(test)]
mod tests;
