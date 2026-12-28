use std::fmt::Debug;
use std::ops::ControlFlow;

use super::NodeVisitor;

/// Immutable sequence, identical in value and order on every traversal.
pub trait WireSequence: Debug {
    /// Visits elements until completion or the callback's first break.
    fn visit_elements(&self, visitor: &mut NodeVisitor<'_>) -> ControlFlow<()>;
}
