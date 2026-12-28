use std::fmt;
use std::ops::ControlFlow;

use super::{NodeVisitor, WireValue};

/// Callback-scoped provider of a represented member value.
pub struct RepresentedValue<'a> {
    visit: &'a dyn Fn(&mut NodeVisitor<'_>) -> ControlFlow<()>,
}

impl<'a> RepresentedValue<'a> {
    /// Binds the value projection to the current member traversal.
    pub fn new(visit: &'a dyn Fn(&mut NodeVisitor<'_>) -> ControlFlow<()>) -> Self {
        Self { visit }
    }
}

impl fmt::Debug for RepresentedValue<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("RepresentedValue")
            .finish_non_exhaustive()
    }
}

impl WireValue for RepresentedValue<'_> {
    fn visit_root(&self, visitor: &mut NodeVisitor<'_>) -> ControlFlow<()> {
        (self.visit)(visitor)
    }
}
