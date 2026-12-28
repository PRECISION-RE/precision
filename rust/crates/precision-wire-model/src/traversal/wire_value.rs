use std::fmt::Debug;
use std::ops::ControlFlow;

use super::NodeVisitor;

/// Audited immutable model projection, delivered only through a scoped root callback.
///
/// An implementation delivers exactly one root node per call, borrowed only for the duration of the callback.
/// Callers project a value with [`project`](super::project) and a nested value with
/// [`visit_child`](super::visit_child); a direct call is reserved for delegating forwarders.
pub trait WireValue: Debug {
    /// Semantic Option absence, independent of the projected JSON shape.
    fn is_absent_option(&self) -> bool {
        false
    }

    /// Delivers the root node to `visitor` and returns the first break of the callback.
    fn visit_root(&self, visitor: &mut NodeVisitor<'_>) -> ControlFlow<()>;
}
