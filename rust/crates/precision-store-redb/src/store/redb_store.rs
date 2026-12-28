use std::path::Path;
use std::sync::Arc;

use precision_store::{BackendError, OpenError, Store, StoreError};
use redb::{Database, DatabaseError, Durability, ReadableDatabase, StorageBackend};

use super::CommitState;
use crate::access::backend;
use crate::reader::RedbReader;
use crate::writer::RedbWriter;

/// A store kept in one redb database file.
#[derive(Debug)]
pub struct RedbStore {
    database: Database,
    commits: Arc<CommitState>,
}

impl RedbStore {
    /// Opens the store on a storage backend of the caller, creating it when the backend is empty.
    ///
    /// # Errors
    ///
    /// [`OpenError::AlreadyOpen`] when another writer holds the backend, [`OpenError::Backend`] when redb fails,
    /// including when it cannot repair what a crash left.
    pub fn open_with_backend(storage: impl StorageBackend) -> Result<Self, OpenError> {
        let database = Database::builder()
            .create_with_backend(storage)
            .map_err(Self::open_error)?;
        Ok(Self::new(database, CommitState::default()))
    }

    /// Returns the combined bytes in Redb's read cache and write buffer at this instant.
    #[cfg(feature = "native-storage-measurements")]
    pub fn native_cache_bytes(&self) -> usize {
        self.database.cache_stats().used_bytes()
    }

    fn new(database: Database, commits: CommitState) -> Self {
        Self {
            database,
            commits: Arc::new(commits),
        }
    }

    fn open_error(error: DatabaseError) -> OpenError {
        match error {
            DatabaseError::DatabaseAlreadyOpen => OpenError::AlreadyOpen,
            other => OpenError::Backend(BackendError::new(other)),
        }
    }
}

impl Store for RedbStore {
    type Reader = RedbReader;
    type Writer = RedbWriter;

    fn open(path: &Path) -> Result<Self, OpenError> {
        Database::create(path)
            .map(|database| Self::new(database, CommitState::for_file()))
            .map_err(Self::open_error)
    }

    fn read(&self) -> Result<Self::Reader, StoreError> {
        let before = self.commits.sample();
        let transaction = self.database.begin_read().map_err(backend)?;
        let snapshot = before.filter(|id| self.commits.sample().as_ref() == Some(id));
        Ok(RedbReader::new(transaction, snapshot))
    }

    fn write(&self) -> Result<Self::Writer, StoreError> {
        let mut transaction = self
            .commits
            .begin(|| self.database.begin_write().map_err(backend))?;
        transaction
            .set_durability(Durability::Immediate)
            .map_err(backend)?;
        transaction.set_two_phase_commit(true);
        transaction.set_quick_repair(true);
        Ok(RedbWriter::new(transaction, Arc::clone(&self.commits)))
    }
}
