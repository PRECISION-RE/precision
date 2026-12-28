use precision_wire_model::{NodeVisitor, WireValue};

use super::scalar_value::ScalarValue;

/// Immutable borrowed wire view of a scalar value.
pub struct ScalarValueView<'a, T: WireValue>(&'a ScalarValue<T>);

impl<'a, T: WireValue> ScalarValueView<'a, T> {
    pub(super) const fn new(value: &'a ScalarValue<T>) -> Self {
        Self(value)
    }
}

impl<T: WireValue> Copy for ScalarValueView<'_, T> {}
impl<T: WireValue> Clone for ScalarValueView<'_, T> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<T: WireValue> std::fmt::Debug for ScalarValueView<'_, T> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_tuple("ScalarValueView")
            .field(&self.0)
            .finish()
    }
}

impl<T: WireValue> WireValue for ScalarValueView<'_, T> {
    fn visit_root(&self, visitor: &mut NodeVisitor<'_>) -> std::ops::ControlFlow<()> {
        WireValue::visit_root(self.0, visitor)
    }
}
