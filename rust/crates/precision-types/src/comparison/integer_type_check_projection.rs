use precision_wire_model::{
    MemberVisitor, NodeVisitor, WireNode, WireObject, WireText, WireValue, visit_child,
};

use super::IntegerRangeViolation;
use crate::{IntegerValue, TypeId};

/// Borrowed range witness shared by owned and scoped checks.
#[derive(Debug)]
pub(super) struct IntegerTypeCheckProjection<'a> {
    pub(super) value: &'a IntegerValue,
    pub(super) declared_type: TypeId,
    pub(super) violation: Option<&'a IntegerRangeViolation>,
    pub(super) definitions: &'a Vec<TypeId>,
}

impl IntegerTypeCheckProjection<'_> {
    /// Compares the same fields under the original checkpoint.
    pub(super) fn compare_checked<E>(
        &self,
        other: &Self,
        checkpoint: &mut impl FnMut() -> Result<(), E>,
    ) -> Result<std::cmp::Ordering, E> {
        let value = self.value.compare_checked(other.value, checkpoint)?;
        if value != std::cmp::Ordering::Equal {
            return Ok(value);
        }
        checkpoint()?;
        let fixed = self
            .declared_type
            .cmp(&other.declared_type)
            .then_with(|| self.violation.cmp(&other.violation));
        if fixed != std::cmp::Ordering::Equal {
            return Ok(fixed);
        }
        super::compare_type_id_slices::compare_type_id_slices(
            self.definitions,
            other.definitions,
            checkpoint,
        )
    }
}

impl WireValue for IntegerTypeCheckProjection<'_> {
    fn visit_root(&self, visitor: &mut NodeVisitor<'_>) -> std::ops::ControlFlow<()> {
        visitor(WireNode::Object(self))
    }
}

impl WireObject for IntegerTypeCheckProjection<'_> {
    fn visit_members(&self, visitor: &mut MemberVisitor<'_>) -> std::ops::ControlFlow<()> {
        visit_child(self.value, &mut |node| {
            visitor(WireText::Utf8("value"), node)
        })?;
        visit_child(&self.declared_type, &mut |node| {
            visitor(WireText::Utf8("declared_type"), node)
        })?;
        visit_child(&self.violation, &mut |node| {
            visitor(WireText::Utf8("violation"), node)
        })?;
        visit_child(self.definitions, &mut |node| {
            visitor(WireText::Utf8("definitions"), node)
        })
    }
}
