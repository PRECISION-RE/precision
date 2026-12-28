use super::ResolvedProperty;
use precision_wire_model::{NodeVisitor, WireValue};

/// Immutable borrowed wire view of a resolved property.
pub struct ResolvedPropertyView<'a, T>(&'a ResolvedProperty<T>);
impl<'a, T: WireValue> ResolvedPropertyView<'a, T> {
    pub(super) const fn new(value: &'a ResolvedProperty<T>) -> Self {
        Self(value)
    }
}
impl<T> Copy for ResolvedPropertyView<'_, T> {}
impl<T> Clone for ResolvedPropertyView<'_, T> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<T: std::fmt::Debug> std::fmt::Debug for ResolvedPropertyView<'_, T> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_tuple("ResolvedPropertyView")
            .field(&self.0)
            .finish()
    }
}
impl<T: WireValue> WireValue for ResolvedPropertyView<'_, T> {
    fn visit_root(&self, visitor: &mut NodeVisitor<'_>) -> std::ops::ControlFlow<()> {
        WireValue::visit_root(self.0, visitor)
    }
}
