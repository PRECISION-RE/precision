use std::alloc::Layout;
use std::any::Any;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

use precision_wire_model::SourceScratchReceipt;
use triomphe::{Arc, UniqueArc};
use unsize::{CoerceUnsize, Coercion};

use super::LiveMemoryReservation;

/// The original workspace ledger and its control allocation registration.
#[derive(Debug)]
pub(super) struct SharedMemoryCounter {
    inner: Option<Arc<Option<CounterState>>>,
}

#[derive(Debug)]
pub(super) struct CounterState {
    pub(super) retained: AtomicU64,
    pub(super) control_bytes: u64,
    pub(super) registration: Option<LiveMemoryReservation>,
}

impl SharedMemoryCounter {
    /// Transfers ownership of the debit into a receipt on the original ledger.
    #[expect(
        clippy::expect_used,
        reason = "only drop, reclaim and receipt take the allocation"
    )]
    pub(super) fn source_receipt(mut self, bytes: u64) -> SourceScratchReceipt {
        let backing = self.inner.take().expect("live shared counter");
        SourceScratchReceipt::transferred_debit(
            backing.unsize(Coercion!(to dyn Any + Send + Sync)),
            bytes,
            Self::retire_source_debit,
        )
    }

    #[expect(
        clippy::expect_used,
        reason = "a receipt keeps its published ledger, which retains every debit it transferred"
    )]
    fn retire_source_debit(backing: &(dyn Any + Send + Sync), bytes: u64) {
        let counter = backing
            .downcast_ref::<Option<CounterState>>()
            .and_then(Option::as_ref)
            .expect("source receipt keeps its published workspace ledger");
        counter
            .retained
            .try_update(Ordering::AcqRel, Ordering::Acquire, |current| {
                current.checked_sub(bytes)
            })
            .expect("released source debit exceeds retained bytes");
    }

    pub(super) fn allocation_bytes() -> Option<u64> {
        // The pinned triomphe allocation contains one reference counter before the value.
        let (layout, _) = Layout::new::<AtomicUsize>()
            .extend(Layout::new::<Option<CounterState>>())
            .ok()?;
        u64::try_from(layout.pad_to_align().size()).ok()
    }

    pub(super) fn prepare() -> Result<UniqueArc<Option<CounterState>>, triomphe::AllocError> {
        UniqueArc::try_new(None)
    }

    pub(super) fn publish(
        mut prepared: UniqueArc<Option<CounterState>>,
        retained: u64,
        control_bytes: u64,
        registration: Option<LiveMemoryReservation>,
    ) -> Self {
        *prepared = Some(CounterState {
            retained: AtomicU64::new(retained),
            control_bytes,
            registration,
        });
        Self {
            inner: Some(UniqueArc::shareable(prepared)),
        }
    }

    /// The shared allocation, held until the counter is dropped, reclaimed or turned into a receipt.
    #[expect(
        clippy::expect_used,
        reason = "only drop, reclaim and receipt take the allocation"
    )]
    fn live(&self) -> &Arc<Option<CounterState>> {
        self.inner.as_ref().expect("live shared counter")
    }

    #[expect(clippy::expect_used, reason = "a counter is built published")]
    pub(super) fn retained(&self) -> &AtomicU64 {
        &self
            .live()
            .as_ref()
            .as_ref()
            .expect("published counter")
            .retained
    }

    #[expect(
        clippy::expect_used,
        reason = "only drop, reclaim and receipt take the allocation, and a counter is built published"
    )]
    pub(super) fn try_reclaim(mut self) -> Result<CounterState, Self> {
        let inner = self.inner.take().expect("live shared counter");
        match Arc::try_unique(inner) {
            Ok(unique) => Ok(UniqueArc::into_inner(unique).expect("published counter")),
            Err(inner) => {
                self.inner = Some(inner);
                Err(self)
            }
        }
    }

    pub(super) fn retained_bytes(&self) -> u64 {
        self.retained().load(Ordering::Acquire)
    }

    pub(super) fn same_workspace(&self, other: &Self) -> bool {
        Arc::ptr_eq(self.live(), other.live())
    }
}

impl Clone for SharedMemoryCounter {
    fn clone(&self) -> Self {
        Self {
            inner: Some(Arc::clone(self.live())),
        }
    }
}

impl Drop for SharedMemoryCounter {
    fn drop(&mut self) {
        if let Some(inner) = self.inner.take()
            && let Some(unique) = Arc::into_unique(inner)
        {
            drop(UniqueArc::into_inner(unique));
        }
    }
}
