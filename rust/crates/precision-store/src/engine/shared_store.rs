use std::path::Path;
use std::sync::Arc;

use super::Store;
use crate::error::{OpenError, StoreError};

/// A store held by several owners at once.
///
/// The engine's hold on the store ends when the last owner drops it. A process that must keep a store while it hands
/// the store to something that may fail and drop it, such as the opening of a project over it, keeps one owner back:
/// the failure then releases that attempt's owner and not the store, so no other process can take the store between
/// the attempt and the next one.
#[derive(Debug)]
pub struct SharedStore<S: Store>(Arc<S>);

impl<S: Store> SharedStore<S> {
    /// Another owner of the same open store.
    #[must_use]
    pub fn share(&self) -> Self {
        Self(Arc::clone(&self.0))
    }
}

impl<S: Store> Clone for SharedStore<S> {
    fn clone(&self) -> Self {
        self.share()
    }
}

impl<S: Store> Store for SharedStore<S> {
    type Reader = S::Reader;
    type Writer = S::Writer;

    fn open(path: &Path) -> Result<Self, OpenError> {
        S::open(path).map(|store| Self(Arc::new(store)))
    }

    fn read(&self) -> Result<Self::Reader, StoreError> {
        self.0.read()
    }

    fn write(&self) -> Result<Self::Writer, StoreError> {
        self.0.write()
    }
}
