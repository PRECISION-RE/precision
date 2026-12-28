use std::collections::BTreeMap;
use std::sync::{Mutex, MutexGuard, PoisonError};

use super::error::RecordError;
use super::in_flight_record::InFlightRecord;
use super::invocation_count::InvocationCount;
use crate::identity::PassIdentity;

/// An in-flight record held in memory.
///
/// Concurrent invocations retain protection until their final completion.
/// Process-local storage provides no restart protection.
#[derive(Debug, Default)]
pub struct MemoryInFlightRecord {
    running: Mutex<BTreeMap<PassIdentity, InvocationCount>>,
}

impl MemoryInFlightRecord {
    /// An empty record.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// The identities currently noted, in order.
    #[must_use]
    pub fn running(&self) -> Vec<PassIdentity> {
        self.lock().keys().cloned().collect()
    }

    fn lock(&self) -> MutexGuard<'_, BTreeMap<PassIdentity, InvocationCount>> {
        self.running.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl InFlightRecord for MemoryInFlightRecord {
    fn begin(&self, identity: &PassIdentity) -> Result<(), RecordError> {
        let mut running = self.lock();
        let count = match running.get(identity) {
            Some(count) => count.increment().map_err(RecordError::write_failed)?,
            None => InvocationCount::default(),
        };
        running.insert(identity.clone(), count);
        Ok(())
    }

    fn end(&self, identity: &PassIdentity) -> Result<(), RecordError> {
        let mut running = self.lock();
        if let Some(count) = running.get(identity) {
            match count.decrement() {
                Some(count) => {
                    running.insert(identity.clone(), count);
                }
                None => {
                    running.remove(identity);
                }
            }
        }
        Ok(())
    }
}
