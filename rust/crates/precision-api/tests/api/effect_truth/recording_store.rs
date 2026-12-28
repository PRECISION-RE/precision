use precision_store::{OpenError, Store, StoreError};
use std::path::Path;
use std::sync::Arc;

use super::log::{WriteLog, opened, record};
use super::recording_writer::RecordingWriter;
use super::store_write::StoreWrite;

/// A store that records every write asked of the store it wraps, and reads as that store does.
#[derive(Debug)]
pub(super) struct RecordingStore<S> {
    inner: S,
    log: WriteLog,
}

impl<S: Store> Store for RecordingStore<S> {
    type Reader = S::Reader;
    type Writer = RecordingWriter<S::Writer>;

    fn open(path: &Path) -> Result<Self, OpenError> {
        Ok(Self {
            inner: S::open(path)?,
            log: opened(path),
        })
    }

    fn read(&self) -> Result<Self::Reader, StoreError> {
        self.inner.read()
    }

    fn write(&self) -> Result<Self::Writer, StoreError> {
        record(&self.log, StoreWrite::Acquired);
        let inner = self.inner.write()?;
        Ok(RecordingWriter {
            inner,
            log: Arc::clone(&self.log),
        })
    }
}
