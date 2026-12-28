use std::sync::{Arc, Mutex, MutexGuard};

use super::disk_state::DiskState;
use super::power_cut_backend::PowerCutBackend;
use super::survival_policy::SurvivalPolicy;

/// A simulated disk that can lose power.
///
/// The disk hands out storage backends for redb, counts the operations they perform, and on request fails from a
/// chosen operation on, as a power cut does. It then yields the image a real disk could hold after the cut, for
/// the recovery tests to reopen.
#[derive(Debug, Clone, Default)]
pub struct PowerCutDisk {
    state: Arc<Mutex<DiskState>>,
}

impl PowerCutDisk {
    /// An empty disk.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// A disk holding `image`, all of it flushed.
    #[must_use]
    pub fn from_image(image: Vec<u8>) -> Self {
        Self {
            state: Arc::new(Mutex::new(DiskState::with_image(image))),
        }
    }

    /// A storage backend on this disk; every backend of a disk shares its state.
    #[must_use]
    pub fn backend(&self) -> PowerCutBackend {
        PowerCutBackend::new(Arc::clone(&self.state))
    }

    /// Operations performed so far: writes, resizes and syncs.
    #[must_use]
    pub fn operations(&self) -> u64 {
        self.lock().operations()
    }

    /// Makes the operation numbered `operations`, counted from the creation of the disk, and every later one fail.
    pub fn cut_power_at_operation(&self, operations: u64) {
        self.lock().arm(operations);
    }

    /// Whether the power has failed.
    #[must_use]
    pub fn lost_power(&self) -> bool {
        self.lock().lost_power()
    }

    /// The image the disk holds after a power cut that keeps what `policy` names of the unsynced writes.
    #[must_use]
    pub fn surviving_image(&self, policy: SurvivalPolicy) -> Vec<u8> {
        self.lock().surviving_image(policy)
    }

    fn lock(&self) -> MutexGuard<'_, DiskState> {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}
