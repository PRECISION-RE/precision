use super::set_value::SetValue;
use precision_wire_model::{NodeVisitor, WireValue};

/// Immutable borrowed wire view of a set value.
pub struct SetValueView<'a, T>(&'a SetValue<T>);

impl<'a, T: WireValue> SetValueView<'a, T> {
    pub(super) const fn new(value: &'a SetValue<T>) -> Self {
        Self(value)
    }
}

impl<T> Copy for SetValueView<'_, T> {}
impl<T> Clone for SetValueView<'_, T> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<T: std::fmt::Debug> std::fmt::Debug for SetValueView<'_, T> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_tuple("SetValueView")
            .field(&self.0)
            .finish()
    }
}
impl<T: WireValue> WireValue for SetValueView<'_, T> {
    fn visit_root(&self, visitor: &mut NodeVisitor<'_>) -> std::ops::ControlFlow<()> {
        WireValue::visit_root(self.0, visitor)
    }
}
