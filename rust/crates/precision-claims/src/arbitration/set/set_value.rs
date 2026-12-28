use super::SetMember;
use crate::claims::ClaimId;
use serde::Serialize;

/// Per-member outcomes and intact claims certifying a closed effective set.
#[derive(Debug, Clone, PartialEq, Eq, Hash, bon::Builder, Serialize)]
pub struct SetValue<T> {
    entries: Vec<SetMember<T>>,
    closed_by: Vec<ClaimId>,
}

impl<T: precision_wire_model::WireValue> SetValue<T> {
    /// Borrows the immutable wire representation.
    #[must_use]
    pub fn wire_view(&self) -> super::set_value_view::SetValueView<'_, T> {
        super::set_value_view::SetValueView::new(self)
    }

    fn projection(&self) -> super::set_value_projection::SetValueProjection<'_> {
        super::set_value_projection::SetValueProjection {
            entries: &self.entries,
            closed_by: &self.closed_by,
        }
    }
}

impl<T: precision_wire_model::WireValue> precision_wire_model::WireValue for SetValue<T> {
    fn visit_root(
        &self,
        visitor: &mut precision_wire_model::NodeVisitor<'_>,
    ) -> std::ops::ControlFlow<()> {
        precision_wire_model::WireValue::visit_root(&self.projection(), visitor)
    }
}

impl<T: precision_wire_model::WireValue> precision_wire_model::WireObject for SetValue<T> {
    fn visit_members(
        &self,
        visitor: &mut precision_wire_model::MemberVisitor<'_>,
    ) -> std::ops::ControlFlow<()> {
        precision_wire_model::WireObject::visit_members(&self.projection(), visitor)
    }
    fn visit_represented_members(
        &self,
        visitor: &mut precision_wire_model::RepresentedMemberVisitor<'_>,
    ) -> std::ops::ControlFlow<()> {
        precision_wire_model::WireObject::visit_represented_members(&self.projection(), visitor)
    }
}

impl<T> SetValue<T> {
    /// Every proposed member, including excluded members and unresolved membership ties.
    #[must_use]
    pub fn entries(&self) -> &[SetMember<T>] {
        &self.entries
    }

    /// Claims asserting exactly the resolved effective membership, sorted by identity.
    #[must_use]
    pub fn closed_by(&self) -> &[ClaimId] {
        &self.closed_by
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn closed_empty_sets_remain_distinct_from_open_empty_sets() {
        let claim = ClaimId::from_digest([7; 32]);
        let closed = SetValue::<u32>::builder()
            .entries(vec![])
            .closed_by(vec![claim])
            .build();
        let open = SetValue::<u32>::builder()
            .entries(vec![])
            .closed_by(vec![])
            .build();
        assert_eq!(closed.entries(), []);
        assert_eq!(closed.closed_by(), &[claim]);
        assert_eq!(open.closed_by(), []);
        assert_ne!(
            serde_json::to_value(&closed).unwrap(),
            serde_json::to_value(&open).unwrap()
        );
    }
}
