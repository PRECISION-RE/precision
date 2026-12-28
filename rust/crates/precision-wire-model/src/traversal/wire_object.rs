use std::fmt::Debug;
use std::ops::ControlFlow;

use super::{MemberVisitor, RepresentedMemberVisitor};

/// Immutable represented object members, identical on every traversal.
pub trait WireObject: Debug {
    /// Visits each represented member until completion or the callback's first break.
    fn visit_members(&self, visitor: &mut MemberVisitor<'_>) -> ControlFlow<()>;

    /// Visits represented names with scoped value providers.
    fn visit_represented_members(
        &self,
        visitor: &mut RepresentedMemberVisitor<'_>,
    ) -> ControlFlow<()> {
        self.visit_members(&mut |name, value| visitor(name, &value))
    }
}
