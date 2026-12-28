use super::timed_writer::TimedWriter;
use precision_clock::ManualClock;
use precision_store::{OpenError, Store, StoreError};
use precision_store_redb::RedbStore;
use std::{
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

pub(super) struct TimedStore {
    pub inner: RedbStore,
    pub clock: Arc<ManualClock>,
    pub delayed: Arc<AtomicBool>,
    pub during_acquisition: bool,
}

impl Store for TimedStore {
    type Reader = <RedbStore as Store>::Reader;
    type Writer = TimedWriter;

    fn open(path: &Path) -> Result<Self, OpenError> {
        Ok(Self {
            inner: RedbStore::open(path)?,
            clock: Arc::new(ManualClock::new()),
            delayed: Arc::new(AtomicBool::new(false)),
            during_acquisition: true,
        })
    }

    fn read(&self) -> Result<Self::Reader, StoreError> {
        self.inner.read()
    }

    fn write(&self) -> Result<Self::Writer, StoreError> {
        let inner = self.inner.write()?;
        if self.during_acquisition && self.delayed.load(Ordering::SeqCst) {
            self.clock.advance(Duration::from_millis(4));
        }
        Ok(TimedWriter {
            inner,
            clock: Arc::clone(&self.clock),
            delayed: Arc::clone(&self.delayed),
            during_payload: !self.during_acquisition,
        })
    }
}
