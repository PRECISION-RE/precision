use std::ops::ControlFlow;

use precision_wire_model::{RepresentedMemberVisitor, WireText};

use crate::{ResourceBound, ResourceLimit};

/// Visits registry names with the matching scoped limit providers.
pub(super) fn visit_represented_bounds(
    bounds: impl Iterator<Item = (ResourceBound, ResourceLimit)>,
    visitor: &mut RepresentedMemberVisitor<'_>,
) -> ControlFlow<()> {
    for (bound, limit) in bounds {
        visitor(WireText::Utf8(bound.name()), &limit)?;
    }
    ControlFlow::Continue(())
}
