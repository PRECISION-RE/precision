use super::{PendingMemoryCharge, ScopedMemory};
use crate::ResourceAdmission;

/// Mirrors a child workspace's numeric debit in its caller's ledger.
///
/// The child owns each provider registration in its own reservation. Only the
/// byte count can be reduced from an aggregate measurement. It is refreshed
/// before every admission and when the child returns control to its caller.
#[derive(Debug)]
pub struct DelegatedMemory<'memory, 'resources, A: ResourceAdmission + ?Sized> {
    parent: &'memory ScopedMemory<'resources, A>,
    charged: u64,
}

impl<'memory, 'resources, A: ResourceAdmission + ?Sized> DelegatedMemory<'memory, 'resources, A> {
    /// Starts a child account without any live grants.
    #[must_use]
    pub const fn new(parent: &'memory ScopedMemory<'resources, A>) -> Self {
        Self { parent, charged: 0 }
    }

    /// Retires bytes no longer held in the child. Growing requires admission.
    pub fn retain(&mut self, live: u64) {
        if let Some(released) = self.charged.checked_sub(live) {
            self.parent.release(released);
            self.charged = live;
        }
    }

    /// Admits growth of a child guard against the caller's current account.
    ///
    /// # Errors
    /// The caller's original arithmetic or live admission refusal.
    pub fn admit_live_memory(
        &mut self,
        current: u64,
        additional: u64,
        registration: &mut A::Registration,
    ) -> Result<(), A::Error> {
        self.admit(current, additional, registration, A::admit_live_memory)
    }

    /// Admits a new source grant with the registration of that exact child guard.
    ///
    /// # Errors
    /// The caller's original arithmetic or source admission refusal.
    pub fn admit_source_scratch(
        &mut self,
        current: u64,
        additional: u64,
        registration: &mut A::Registration,
    ) -> Result<(), A::Error> {
        self.admit(current, additional, registration, A::admit_source_scratch)
    }

    fn admit(
        &mut self,
        current: u64,
        additional: u64,
        registration: &mut A::Registration,
        admit: impl FnOnce(&A, u64, u64, &mut A::Registration) -> Result<(), A::Error>,
    ) -> Result<(), A::Error> {
        self.retain(current);
        let total = self.parent.checked_bytes(self.charged, additional)?;
        let prior = self.parent.reserve_numeric(additional)?;
        let mut pending = PendingMemoryCharge {
            memory: self.parent,
            bytes: additional,
            committed: false,
        };
        admit(self.parent.admission, prior, additional, registration)?;
        self.charged = total;
        pending.committed = true;
        Ok(())
    }
}

impl<A: ResourceAdmission + ?Sized> Drop for DelegatedMemory<'_, '_, A> {
    fn drop(&mut self) {
        self.retain(0);
    }
}
