use std::error::Error;

use super::{ReserveError, ReservedFill};
use crate::error::{CommitError, StoreError};
use crate::read::StoreRead;
use crate::table::TableName;

/// The write transaction of a store; dropping it without a commit rolls its changes back.
pub trait StoreWriter: StoreRead {
    /// Sets the value under `key` in `table`, creating the table when it does not exist.
    ///
    /// # Errors
    ///
    /// [`StoreError::Backend`] when the engine fails.
    fn put(&mut self, table: TableName<'_>, key: &[u8], value: &[u8]) -> Result<(), StoreError>;

    /// Removes the entry under `key` in `table`; an entry that does not exist is already removed.
    ///
    /// # Errors
    ///
    /// [`StoreError::Backend`] when the engine fails.
    fn delete(&mut self, table: TableName<'_>, key: &[u8]) -> Result<(), StoreError>;

    /// Removes `table` with every entry it holds, whatever its kind and types; a table that does not exist is
    /// already removed.
    ///
    /// # Errors
    ///
    /// [`StoreError::Backend`] when the engine fails.
    fn drop_table(&mut self, table: TableName<'_>) -> Result<(), StoreError>;

    /// Sets the value under `key` in `table` to exactly `length` bytes emitted by `emit` directly into the engine.
    ///
    /// The emitter sees the reservation through [`ReservedFill`] and must fill it exactly.
    /// A stop or failure leaves the writer unable to commit.
    ///
    /// # Errors
    ///
    /// [`ReserveError::Emitter`] when `emit` fails, [`ReserveError::Fill`] when the emission is not exact,
    /// [`ReserveError::Store`] when the engine fails.
    fn reserve<E: Error + 'static>(
        &mut self,
        table: TableName<'_>,
        key: &[u8],
        length: usize,
        emit: impl FnOnce(&mut ReservedFill<'_>) -> Result<std::ops::ControlFlow<()>, E>,
    ) -> Result<std::ops::ControlFlow<()>, ReserveError<E>>;

    /// Applies the changes atomically and durably.
    ///
    /// # Errors
    ///
    /// [`CommitError::Backend`] when the commit fails; the changes may nevertheless be durable.
    /// [`CommitError::IncompleteReservation`] when a reserved write did not complete; nothing is committed.
    /// [`CommitError::TransactionLockPoisoned`] after callback unwind; nothing is committed.
    fn commit(self) -> Result<(), CommitError>;
}
