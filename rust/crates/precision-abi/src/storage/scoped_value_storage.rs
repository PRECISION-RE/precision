use super::ValueStorage;

/// Canonical storage and its original frame and backing grants.
#[derive(Debug)]
pub struct ScopedValueStorage<G> {
    pub(super) value: ValueStorage,
    pub(super) _backing: Option<G>,
    pub(super) _frame: G,
}

impl<G> ScopedValueStorage<G> {
    /// Storage while its original ownership grants remain live.
    #[must_use]
    pub const fn value(&self) -> &ValueStorage {
        &self.value
    }
}
