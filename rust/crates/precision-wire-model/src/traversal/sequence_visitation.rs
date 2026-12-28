use std::ops::ControlFlow;

use super::{NodeVisitor, WireValue, visit_child};

pub(super) fn visit_sequence<'a, T: WireValue + 'a>(
    elements: impl IntoIterator<Item = &'a T>,
    visitor: &mut NodeVisitor<'_>,
) -> ControlFlow<()> {
    for element in elements {
        visit_child(element, visitor)?;
    }
    ControlFlow::Continue(())
}
