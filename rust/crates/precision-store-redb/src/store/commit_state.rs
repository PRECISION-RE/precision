use std::sync::{PoisonError, RwLock};

use precision_store::{BackendError, CommitError, CommittedSnapshot, StoreError};
use redb::WriteTransaction;

#[derive(Debug, Default)]
enum Publication {
    /// A caller-provided backend can change independently.
    #[default]
    Unshared,
    /// The file is held in redb's exclusive writer mode until the store closes.
    Committed(CommittedSnapshot),
    /// The engine may have published before returning an error.
    Uncertain,
}

/// Read identity and writer admission change together at the end of each publication.
#[derive(Debug, Default)]
pub(crate) struct CommitState(RwLock<Publication>);

impl CommitState {
    pub(crate) fn for_file() -> Self {
        Self(RwLock::new(Publication::Committed(
            CommittedSnapshot::default(),
        )))
    }

    fn ensure_writable(&self) -> Result<(), StoreError> {
        let publication = self.0.read().map_err(|_| StoreError::ReopenRequired)?;
        if matches!(*publication, Publication::Uncertain) {
            return Err(StoreError::ReopenRequired);
        }
        Ok(())
    }

    pub(crate) fn begin(
        &self,
        start: impl FnOnce() -> Result<WriteTransaction, StoreError>,
    ) -> Result<WriteTransaction, StoreError> {
        self.ensure_writable()?;
        // Never hold the publication lock while waiting for the engine's writer slot.
        // An earlier commit can fail during the wait, even when the engine returns an error.
        let result = start();
        self.ensure_writable()?;
        result
    }

    /// The caller compares samples taken on both sides of beginning a read.
    /// A busy or poisoned publication means this reader must perform its own verification.
    pub(crate) fn sample(&self) -> Option<CommittedSnapshot> {
        match &*self.0.try_read().ok()? {
            Publication::Committed(snapshot) => Some(snapshot.clone()),
            Publication::Unshared | Publication::Uncertain => None,
        }
    }

    /// No sample is handed out during an engine commit. Even a failed commit may have published.
    pub(crate) fn commit(&self, transaction: WriteTransaction) -> Result<(), CommitError> {
        let mut publication = self.0.write().unwrap_or_else(PoisonError::into_inner);
        transaction.commit().map_err(|error| {
            *publication = Publication::Uncertain;
            CommitError::new(BackendError::new(error))
        })?;
        if let Publication::Committed(snapshot) = &mut *publication {
            *snapshot = CommittedSnapshot::default();
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
