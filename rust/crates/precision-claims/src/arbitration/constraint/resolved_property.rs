use crate::{FactKey, ValueSupport};
use bon::Builder;
use serde::{Deserialize, Serialize};

/// One resolved property with its complete fact identity and supporting claims.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Builder, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ResolvedProperty<T> {
    fact: FactKey,
    support: ValueSupport<T>,
}

impl<T: precision_wire_model::WireValue> ResolvedProperty<T> {
    /// Borrows the immutable wire representation.
    #[must_use]
    pub fn wire_view(&self) -> super::ResolvedPropertyView<'_, T> {
        super::ResolvedPropertyView::new(self)
    }
    fn projection(&self) -> super::ResolvedPropertyProjection<'_> {
        super::ResolvedPropertyProjection {
            fact: self.fact,
            support: &self.support,
        }
    }
}
impl<T: precision_wire_model::WireValue> precision_wire_model::WireValue for ResolvedProperty<T> {
    fn visit_root(
        &self,
        visitor: &mut precision_wire_model::NodeVisitor<'_>,
    ) -> std::ops::ControlFlow<()> {
        precision_wire_model::WireValue::visit_root(&self.projection(), visitor)
    }
}
impl<T: precision_wire_model::WireValue> precision_wire_model::WireObject for ResolvedProperty<T> {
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
impl<T> ResolvedProperty<T> {
    /// Subject, kind and independently resolved property component.
    #[must_use]
    pub const fn fact(&self) -> FactKey {
        self.fact
    }
    /// Effective property value and every supporting claim.
    #[must_use]
    pub const fn support(&self) -> &ValueSupport<T> {
        &self.support
    }
}
