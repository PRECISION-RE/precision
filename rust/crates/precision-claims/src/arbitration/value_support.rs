use crate::claims::ClaimId;
use serde::{Deserialize, Serialize};

/// Asserted value and every live claim supporting it.
#[derive(Debug, Clone, PartialEq, Eq, Hash, bon::Builder, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ValueSupport<T> {
    value: T,
    claims: Vec<ClaimId>,
}

impl<T: precision_wire_model::WireValue> ValueSupport<T> {
    /// Borrows the immutable wire representation.
    #[must_use]
    pub fn wire_view(&self) -> super::value_support_view::ValueSupportView<'_, T> {
        super::value_support_view::ValueSupportView::new(self)
    }

    fn projection(&self) -> super::value_support_projection::ValueSupportProjection<'_> {
        super::value_support_projection::ValueSupportProjection {
            value: &self.value,
            claims: &self.claims,
        }
    }
}

impl<T: precision_wire_model::WireValue> precision_wire_model::WireValue for ValueSupport<T> {
    fn visit_root(
        &self,
        visitor: &mut precision_wire_model::NodeVisitor<'_>,
    ) -> std::ops::ControlFlow<()> {
        precision_wire_model::WireValue::visit_root(&self.projection(), visitor)
    }
}

impl<T: precision_wire_model::WireValue> precision_wire_model::WireObject for ValueSupport<T> {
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

impl<T> ValueSupport<T> {
    /// Supported domain value.
    #[must_use]
    pub const fn value(&self) -> &T {
        &self.value
    }

    /// Supporting claim identifiers in stable order.
    #[must_use]
    pub fn claims(&self) -> &[ClaimId] {
        &self.claims
    }
}
