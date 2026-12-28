use crate::arbitration::ScalarValue;
use crate::value::Membership;
use serde::Serialize;

/// One proposed member and the resolved or unresolved evidence for its membership.
#[derive(Debug, Clone, PartialEq, Eq, Hash, bon::Builder, Serialize)]
pub struct SetMember<T> {
    member: T,
    membership: ScalarValue<Membership>,
}

impl<T: precision_wire_model::WireValue> SetMember<T> {
    /// Borrows the immutable wire representation.
    #[must_use]
    pub fn wire_view(&self) -> super::set_member_view::SetMemberView<'_, T> {
        super::set_member_view::SetMemberView::new(self)
    }

    fn projection(&self) -> super::set_member_projection::SetMemberProjection<'_> {
        super::set_member_projection::SetMemberProjection {
            member: &self.member,
            membership: &self.membership,
        }
    }
}

impl<T: precision_wire_model::WireValue> precision_wire_model::WireValue for SetMember<T> {
    fn visit_root(
        &self,
        visitor: &mut precision_wire_model::NodeVisitor<'_>,
    ) -> std::ops::ControlFlow<()> {
        precision_wire_model::WireValue::visit_root(&self.projection(), visitor)
    }
}

impl<T: precision_wire_model::WireValue> precision_wire_model::WireObject for SetMember<T> {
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

impl<T> SetMember<T> {
    /// Member whose presence was arbitrated.
    #[must_use]
    pub const fn member(&self) -> &T {
        &self.member
    }

    /// Membership decision with complete supporting claim identities.
    #[must_use]
    pub const fn membership(&self) -> &ScalarValue<Membership> {
        &self.membership
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::arbitration::ValueSupport;
    #[test]
    fn a_member_preserves_its_identity_membership_and_support() {
        let entry = SetMember::builder()
            .member(7_u32)
            .membership(ScalarValue::Resolved {
                support: ValueSupport::builder()
                    .value(Membership::Included)
                    .claims(vec![])
                    .build(),
            })
            .build();
        assert_eq!(*entry.member(), 7);
        let ScalarValue::Resolved { support } = entry.membership() else {
            panic!("resolved member");
        };
        assert_eq!(*support.value(), Membership::Included);
        assert_eq!(serde_json::to_value(&entry).unwrap()["member"], 7);
    }
}
