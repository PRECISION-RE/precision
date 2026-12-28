use precision_wire_model::{NodeVisitor, WireValue};

use super::value_support::ValueSupport;

/// Immutable borrowed wire view of value support.
pub struct ValueSupportView<'a, T: WireValue>(&'a ValueSupport<T>);

impl<'a, T: WireValue> ValueSupportView<'a, T> {
    pub(super) const fn new(value: &'a ValueSupport<T>) -> Self {
        Self(value)
    }
}

impl<T: WireValue> Copy for ValueSupportView<'_, T> {}
impl<T: WireValue> Clone for ValueSupportView<'_, T> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<T: WireValue> std::fmt::Debug for ValueSupportView<'_, T> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_tuple("ValueSupportView")
            .field(&self.0)
            .finish()
    }
}

impl<T: WireValue> WireValue for ValueSupportView<'_, T> {
    fn visit_root(&self, visitor: &mut NodeVisitor<'_>) -> std::ops::ControlFlow<()> {
        WireValue::visit_root(self.0, visitor)
    }
}
