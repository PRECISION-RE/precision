use precision_journal::JournalError;
use precision_store::Store;
use precision_version_control::VersionControl;

use super::{open_options::OpenOptions, open_outcome::OpenOutcome};

/// A store this build refuses, held by the process that tried to open it.
///
/// The refusal leaves the store unchanged and the holder keeps the one open store: it can tell the operator why,
/// lift the refusal on the operator's decision, and open the project over the same store afterwards, with no moment
/// at which another process could take the store.
#[derive(Debug)]
pub struct RefusedStore<S: Store> {
    store: S,
    refusal: JournalError,
    options: OpenOptions,
}

impl<S: Store> RefusedStore<S> {
    pub(crate) const fn new(store: S, refusal: JournalError, options: OpenOptions) -> Self {
        Self {
            store,
            refusal,
            options,
        }
    }

    /// The held store.
    #[must_use]
    pub const fn store(&self) -> &S {
        &self.store
    }

    /// The refusal of the derived representation, see
    /// [`JournalError::store_layout_refusal_kind`](precision_journal::JournalError::store_layout_refusal_kind).
    #[must_use]
    pub const fn refusal(&self) -> &JournalError {
        &self.refusal
    }

    /// The held store and opening policy, to lift it or to open a project over it.
    #[must_use]
    pub fn into_store_and_options(self) -> (S, OpenOptions) {
        (self.store, self.options)
    }
}

/// The result of an attempt to open a project that holds a store the build refuses instead of dropping it.
#[derive(Debug)]
#[expect(
    clippy::large_enum_variant,
    reason = "one value per opening, moved once: a box would allocate outside the opening account"
)]
pub enum OpenAttempt<S: Store, V: VersionControl> {
    /// The outcome of the open, as [`Project::open`](crate::Project::open) gives it.
    Opened(OpenOutcome<S, V>),
    /// The build refuses the derived representation of the store; this process holds the store unchanged.
    Refused(RefusedStore<S>),
}
