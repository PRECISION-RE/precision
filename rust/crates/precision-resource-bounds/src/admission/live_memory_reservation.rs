use super::memory_change::MemoryChange;
use super::{ResourceRun, ResourceRunError, ResourceUsage};

/// Releasable live storage registered in one cumulative memory account.
#[derive(Debug)]
pub struct LiveMemoryReservation {
    resources: ResourceRun,
    enclosing: Option<ResourceRun>,
    context: Option<ResourceRun>,
    usage: ResourceUsage,
    bytes: u64,
    sealed: bool,
}

impl LiveMemoryReservation {
    pub(super) fn validate_seal(&self) -> Result<(), ResourceRunError> {
        if self.sealed {
            return Err(self
                .resources
                .root_account_refusal(ResourceRunError::MemoryAccountMismatch));
        }
        super::memory_transaction::transact(
            &self.usage,
            &self.resources,
            self.enclosing.as_ref(),
            self.context.as_ref(),
            MemoryChange::Check { additional: 0 },
        )
    }

    #[expect(
        clippy::expect_used,
        reason = "a producer usage is bound before a reservation of it exists"
    )]
    pub(super) fn prepared_seal(&mut self) -> super::prepared_live_memory::PreparedLiveMemory<'_> {
        let producer = self.usage.producer();
        let binding =
            producer.map(|run| run.producer_memory().expect("validated producer binding"));
        super::prepared_live_memory::PreparedLiveMemory {
            root: self.usage.root(),
            producer,
            binding,
            bytes: &mut self.bytes,
            sealed: &mut self.sealed,
        }
    }

    #[cfg(test)]
    fn prepare_seal(
        &mut self,
    ) -> Result<super::prepared_live_memory::PreparedLiveMemory<'_>, ResourceRunError> {
        self.validate_seal()?;
        Ok(self.prepared_seal())
    }
    pub(super) fn from_initial_live(
        resources: ResourceRun,
        usage: ResourceUsage,
        bytes: u64,
    ) -> Self {
        Self {
            resources,
            enclosing: None,
            context: None,
            usage,
            bytes,
            sealed: false,
        }
    }

    pub(super) fn new(
        resources: ResourceRun,
        enclosing: Option<ResourceRun>,
        context: Option<ResourceRun>,
        usage: ResourceUsage,
    ) -> Self {
        Self {
            resources,
            enclosing,
            context,
            usage,
            bytes: 0,
            sealed: false,
        }
    }

    pub(super) fn belongs_to(&self, resources: &ResourceRun, usage: &ResourceUsage) -> bool {
        self.resources.same_run(resources)
            && self.enclosing.is_none()
            && self.context.is_none()
            && self.usage.same_account(usage)
    }

    pub(super) fn belongs_to_composite(
        &self,
        resources: &ResourceRun,
        enclosing: Option<&ResourceRun>,
        context: Option<&ResourceRun>,
        usage: &ResourceUsage,
    ) -> bool {
        fn matches(left: Option<&ResourceRun>, right: Option<&ResourceRun>) -> bool {
            match (left, right) {
                (Some(left), Some(right)) => left.same_run(right),
                (None, None) => true,
                _ => false,
            }
        }
        self.resources.same_run(resources)
            && matches(self.enclosing.as_ref(), enclosing)
            && matches(self.context.as_ref(), context)
            && self.usage.same_account(usage)
    }

    /// Admits additional bytes into this reservation.
    ///
    /// # Errors
    /// Original declaration, arithmetic or cumulative memory refusal.
    pub fn grow(&mut self, additional: u64) -> Result<(), ResourceRunError> {
        super::memory_transaction::transact(
            &self.usage,
            &self.resources,
            self.enclosing.as_ref(),
            self.context.as_ref(),
            MemoryChange::LiveAdd {
                additional,
                owned: self.bytes,
            },
        )?;
        self.bytes = self.bytes.wrapping_add(additional);
        self.sealed = false;
        Ok(())
    }

    /// Releases bytes owned by this reservation.
    pub fn shrink(&mut self, bytes: u64) -> bool {
        self.try_shrink(bytes).unwrap_or(false)
    }

    /// Releases bytes while preserving a resource failure.
    ///
    /// Returns `false` when the reservation owns fewer than `bytes`.
    ///
    /// # Errors
    /// The original resource-account failure.
    pub fn try_shrink(&mut self, bytes: u64) -> Result<bool, ResourceRunError> {
        let Some(remaining) = self.bytes.checked_sub(bytes) else {
            return Ok(false);
        };
        if let Err(error) = super::memory_transaction::transact(
            &self.usage,
            &self.resources,
            self.enclosing.as_ref(),
            self.context.as_ref(),
            MemoryChange::LiveRelease { bytes },
        ) {
            self.resources.refuse(error);
            return Err(self.resources.root_account_refusal(error));
        }
        self.bytes = remaining;
        Ok(true)
    }

    /// Moves this reservation into cumulative retained accounting exactly once.
    ///
    /// # Errors
    /// Original declaration or cumulative memory refusal.
    pub fn adopt(&mut self) -> Result<(), ResourceRunError> {
        super::memory_transaction::transact(
            &self.usage,
            &self.resources,
            self.enclosing.as_ref(),
            self.context.as_ref(),
            MemoryChange::Adopt { bytes: self.bytes },
        )?;
        self.bytes = 0;
        Ok(())
    }
}

impl Drop for LiveMemoryReservation {
    fn drop(&mut self) {
        if self.sealed {
            return;
        }
        if let Err(error) = super::memory_transaction::transact(
            &self.usage,
            &self.resources,
            self.enclosing.as_ref(),
            self.context.as_ref(),
            MemoryChange::LiveRelease { bytes: self.bytes },
        ) {
            self.resources.refuse(error);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{BoundDeclarations, BoundRole, ResourceBound, ResourceBounds};

    #[test]
    fn prepared_seal_moves_only_owned_live_bytes_after_competing_admission() {
        let declarations: BoundDeclarations = [(ResourceBound::PassMemory, BoundRole::Attestation)]
            .into_iter()
            .collect();
        let restrictive = ResourceRun::new(
            &ResourceBounds::builder().pass_memory_bytes(10).build(),
            &declarations,
        );
        let permissive = ResourceRun::new(
            &ResourceBounds::builder().pass_memory_bytes(20).build(),
            &declarations,
        );
        let usage = ResourceUsage::default();
        let mut owned = restrictive.reserve_live_memory(&usage, 5).unwrap();
        let prepared = owned.prepare_seal().unwrap();
        let sibling = permissive.reserve_live_memory(&usage, 10).unwrap();
        prepared.seal();
        {
            let state = usage.lock();
            assert_eq!((state.retained, state.live), (5, 10));
        }
        drop(owned);
        drop(sibling);
        let state = usage.lock();
        assert_eq!((state.retained, state.live), (5, 0));
    }

    #[test]
    fn abandoned_preparation_keeps_live_ownership_releasable() {
        let declarations: BoundDeclarations = [(ResourceBound::PassMemory, BoundRole::Attestation)]
            .into_iter()
            .collect();
        let run = ResourceRun::new(&ResourceBounds::default(), &declarations);
        let usage = ResourceUsage::default();
        let mut owned = run.reserve_live_memory(&usage, 3).unwrap();
        {
            let _abandoned = owned.prepare_seal().unwrap();
        }
        assert_eq!(usage.lock().live, 3);
        drop(owned);
        let state = usage.lock();
        assert_eq!((state.retained, state.live), (0, 0));
    }
}
