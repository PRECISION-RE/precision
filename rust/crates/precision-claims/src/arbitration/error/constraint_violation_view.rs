use super::ConstraintViolation;
use precision_wire_model::{NodeVisitor, WireValue};

/// Immutable borrowed wire view of a constraint violation.
#[derive(Debug, Clone, Copy)]
pub struct ConstraintViolationView<'a>(&'a ConstraintViolation);

impl<'a> ConstraintViolationView<'a> {
    pub(super) const fn new(value: &'a ConstraintViolation) -> Self {
        Self(value)
    }
}

impl WireValue for ConstraintViolationView<'_> {
    fn visit_root(&self, visitor: &mut NodeVisitor<'_>) -> std::ops::ControlFlow<()> {
        WireValue::visit_root(self.0, visitor)
    }
}
