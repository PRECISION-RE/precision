use precision_wire_model::{NodeVisitor, WireValue};

use super::effective_value::EffectiveValue;

/// Immutable borrowed wire view of an effective value.
#[derive(Debug, Clone, Copy)]
pub struct EffectiveValueView<'a>(&'a EffectiveValue);

impl<'a> EffectiveValueView<'a> {
    pub(super) const fn new(value: &'a EffectiveValue) -> Self {
        Self(value)
    }
}

impl WireValue for EffectiveValueView<'_> {
    fn visit_root(&self, visitor: &mut NodeVisitor<'_>) -> std::ops::ControlFlow<()> {
        WireValue::visit_root(self.0, visitor)
    }
}
