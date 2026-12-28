use std::io;
use std::sync::{Arc, Mutex, MutexGuard};

use redb::StorageBackend;

use super::disk_state::DiskState;

/// The storage backend redb writes to on a [`PowerCutDisk`](super::PowerCutDisk).
#[derive(Debug, Clone)]
pub struct PowerCutBackend {
    state: Arc<Mutex<DiskState>>,
}

impl PowerCutBackend {
    pub(super) const fn new(state: Arc<Mutex<DiskState>>) -> Self {
        Self { state }
    }

    fn lock(&self) -> MutexGuard<'_, DiskState> {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

impl StorageBackend for PowerCutBackend {
    fn len(&self) -> Result<u64, io::Error> {
        self.lock().length()
    }

    fn read(&self, offset: u64, out: &mut [u8]) -> Result<(), io::Error> {
        self.lock().read(offset, out)
    }

    fn set_len(&self, len: u64) -> Result<(), io::Error> {
        self.lock().set_length(len)
    }

    fn sync_data(&self) -> Result<(), io::Error> {
        self.lock().sync()
    }

    fn write(&self, offset: u64, data: &[u8]) -> Result<(), io::Error> {
        self.lock().write(offset, data)
    }
}
