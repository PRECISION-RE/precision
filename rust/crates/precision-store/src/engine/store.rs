use std::path::Path;

use crate::error::{OpenError, StoreError};
use crate::read::StoreRead;
use crate::write::StoreWriter;

/// A transactional store of byte tables, opened by one writer.
pub trait Store: Sized {
    /// Snapshot reader, owned by its transaction so that it can outlive the call that opened it.
    type Reader: StoreRead + Send + Sync + 'static;
    /// Write transaction.
    type Writer: StoreWriter;

    /// Opens the store kept at `path`, creating it when it does not exist.
    ///
    /// # Errors
    ///
    /// [`OpenError::AlreadyOpen`] when another writer holds the store, [`OpenError::Backend`] when the engine fails.
    fn open(path: &Path) -> Result<Self, OpenError>;

    /// A reader on the latest committed snapshot; it never blocks the writer.
    ///
    /// # Errors
    ///
    /// [`StoreError::Backend`] when the engine fails.
    fn read(&self) -> Result<Self::Reader, StoreError>;

    /// A write transaction, waiting for the one in flight to end.
    ///
    /// # Errors
    ///
    /// [`StoreError::ReopenRequired`] after a failed commit, [`StoreError::Backend`] when the engine fails.
    fn write(&self) -> Result<Self::Writer, StoreError>;
}
