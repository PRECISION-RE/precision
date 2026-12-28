use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use futures_channel::oneshot;
use precision_contract::precision::store::v1::StoreLayoutRefusal;
use precision_project::OpenOptions;
use precision_store::Store;

use super::readmission_failure::ReadmissionFailure;
use crate::constants::STORE_REOPEN_KIND;

/// How the held store stands towards a request that needs a served project.
#[derive(Debug)]
pub(super) enum Standing {
    /// The store is refused and not lifted yet.
    Refused(StoreLayoutRefusal),
    /// The project took the store over.
    Released,
    /// The store was lifted and the opening of the project failed.
    Failed(Arc<ReadmissionFailure>),
    /// The opening stopped without a completed project.
    Stopped,
    /// The store was lifted and the project is still opening.
    Opening,
}

/// What the project opening after the lift came to, as far as the handlers must tell.
#[derive(Debug, Clone)]
enum Readmission {
    /// The store was not lifted yet, or the opening has not ended.
    Pending,
    /// The opening failed. The store stays held.
    Failed(Arc<ReadmissionFailure>),
    /// The opening stopped without a completed project.
    Stopped,
}

/// What the maintenance handlers share: the held store, the options the project will open with, and the signal of the
/// lift.
///
/// The store is held by a handle the opening never consumes: the opening works on a clone, so a failed opening drops
/// its clone and the store stays held until [`Self::release`] hands it over for good.
#[derive(Debug)]
pub struct MaintenanceState<S: Store + Clone> {
    store: Mutex<Option<S>>,
    released: AtomicBool,
    options: OpenOptions,
    lifted: Mutex<Option<oneshot::Sender<()>>>,
    readmission: Mutex<Readmission>,
    refusal: Mutex<Option<StoreLayoutRefusal>>,
}

impl<S: Store + Clone> MaintenanceState<S> {
    pub(super) fn new(
        store: S,
        refusal: StoreLayoutRefusal,
        options: OpenOptions,
        lifted: oneshot::Sender<()>,
    ) -> Self {
        Self {
            refusal: Mutex::new(Some(refusal)),
            store: Mutex::new(Some(store)),
            released: AtomicBool::new(false),
            options,
            lifted: Mutex::new(Some(lifted)),
            readmission: Mutex::new(Readmission::Pending),
        }
    }

    /// The options the project opens with after the lift.
    #[must_use]
    pub const fn options(&self) -> &OpenOptions {
        &self.options
    }

    /// The held store, locked for one request; `None` once the holder released it.
    pub(super) fn store(&self) -> MutexGuard<'_, Option<S>> {
        self.store
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// The refusal decided when the store was held, `None` once the lift succeeded.
    ///
    /// Requests read it instead of deciding the layout again: nothing but the lift changes the store here, so the
    /// decision made at hold time is the decision until the lift invalidates it.
    pub(super) fn refusal(&self) -> Option<StoreLayoutRefusal> {
        self.refusal
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    /// Replaces the refusal decided at hold time by `refusal`, which no lift can remedy until the store is reopened.
    ///
    /// A lift whose commit failed leaves the store refusing writes: the refusal it held no longer describes it, and
    /// the remedy it named cannot run.
    pub(super) fn refuse_until_reopened(&self, refusal: StoreLayoutRefusal) {
        *self
            .refusal
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(refusal);
    }

    /// The refusal that the store must be reopened, when a lift left it so.
    pub(super) fn reopen_required(&self) -> Option<StoreLayoutRefusal> {
        self.refusal()
            .filter(|refusal| refusal.kind == STORE_REOPEN_KIND)
    }

    /// How the store stands now, read at one instant from the decisions the state keeps.
    pub(super) fn standing(&self) -> Standing {
        if let Some(refusal) = self.refusal() {
            return Standing::Refused(refusal);
        }
        if self.is_released() {
            return Standing::Released;
        }
        match &*self
            .readmission
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
        {
            Readmission::Pending => Standing::Opening,
            Readmission::Failed(failure) => Standing::Failed(Arc::clone(failure)),
            Readmission::Stopped => Standing::Stopped,
        }
    }

    /// Tells the holder that the lift succeeded, and invalidates the refusal decided at hold time.
    pub(super) fn signal_lifted(&self) {
        self.refusal
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take();
        let sender = self
            .lifted
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take();
        if let Some(sender) = sender {
            // A holder that stopped waiting has nothing to be told.
            sender.send(()).ok();
        }
    }

    /// Another owner of the held store, to open the project over; `None` once the holder released the store.
    ///
    /// The state keeps its own owner, so dropping the returned one, as a failed opening does, never releases the
    /// store.
    pub fn share_store(&self) -> Option<S> {
        self.store().clone()
    }

    /// Releases the held store after the project opened over a clone of it: the project is now its only owner.
    ///
    /// Every handler that comes after this finds no store and answers that the project is being opened.
    pub fn release(&self) {
        self.store().take();
        self.released.store(true, Ordering::SeqCst);
    }

    /// Whether the holder released the store to the project; read without waiting for a lift in flight.
    pub(super) fn is_released(&self) -> bool {
        self.released.load(Ordering::SeqCst)
    }

    /// Records that the opening of the project over the lifted store failed, and why, and returns the failure kept.
    ///
    /// The store stays held and the handlers answer the class of the failure; the caller logs its whole chain.
    pub fn record_readmission_failure(
        &self,
        failure: ReadmissionFailure,
    ) -> Arc<ReadmissionFailure> {
        let failure = Arc::new(failure);
        *self
            .readmission
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) =
            Readmission::Failed(Arc::clone(&failure));
        failure
    }

    /// Records that opening stopped before a project was admitted.
    pub fn record_readmission_stopped(&self) {
        *self
            .readmission
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Readmission::Stopped;
    }
}
