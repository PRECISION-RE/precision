use super::set_member::SetMember;
use precision_wire_model::{NodeVisitor, WireValue};

/// Immutable borrowed wire view of a set member.
pub struct SetMemberView<'a, T>(&'a SetMember<T>);

impl<'a, T: WireValue> SetMemberView<'a, T> {
    pub(super) const fn new(value: &'a SetMember<T>) -> Self {
        Self(value)
    }
}

impl<T> Copy for SetMemberView<'_, T> {}
impl<T> Clone for SetMemberView<'_, T> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<T: std::fmt::Debug> std::fmt::Debug for SetMemberView<'_, T> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_tuple("SetMemberView")
            .field(&self.0)
            .finish()
    }
}
impl<T: WireValue> WireValue for SetMemberView<'_, T> {
    fn visit_root(&self, visitor: &mut NodeVisitor<'_>) -> std::ops::ControlFlow<()> {
        WireValue::visit_root(self.0, visitor)
    }
}
