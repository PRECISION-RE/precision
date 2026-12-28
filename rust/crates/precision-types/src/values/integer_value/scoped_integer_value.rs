use super::IntegerValue;

/// Integer and original grants retaining its inline frame and heap backing.
#[derive(Debug)]
pub struct ScopedIntegerValue<G> {
    pub(super) value: IntegerValue,
    pub(super) _backing: Option<G>,
    pub(super) _frame: G,
}

impl<G> ScopedIntegerValue<G> {
    /// Integer while its original ownership grants remain live.
    #[must_use]
    pub const fn value(&self) -> &IntegerValue {
        &self.value
    }
}
