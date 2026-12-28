use std::ops::ControlFlow;

use super::{SourceChildResume, SourcePosition, SourceProvider, SourceSequenceAdvance};

/// Raw element positions from one immutable source provider.
pub trait SourceSequenceProvider: SourceProvider {
    /// Certifies that complete visits observe one previously validated, immutable sequence.
    ///
    /// The sequence must retain the same ordered positions and element contents throughout
    /// the view. Checkpoint and original provider failures still apply on every visit.
    fn has_stable_elements(&self) -> bool {
        false
    }

    /// Supports ordered element selection without retaining a provider walk across delivery.
    fn can_step_elements(&self) -> bool {
        false
    }

    /// Finishes the preceding element and selects the next position in this sequence.
    ///
    /// The sequence issues this request after verifying the original resume.
    /// Use the original checkpoint and return an empty step when it ends.
    fn next_element(
        &self,
        _request: SourceSequenceAdvance<'_>,
    ) -> ControlFlow<(), Option<SourceChildResume>> {
        ControlFlow::Break(())
    }

    /// Whether the delivered element root can serve a direct model immediately.
    ///
    /// This requires a fully validated immutable representation. Replaying the
    /// same position must deliver the same root without another structural or
    /// transport outcome. The original checkpoint still governs model entry
    /// through [`Self::checkpoint_delivered_element_root`].
    fn can_reuse_delivered_element_root(&self) -> bool {
        false
    }

    /// Checks the original source at the delivered position before direct model entry.
    ///
    /// The default applies to providers without a position-specific checkpoint.
    fn checkpoint_delivered_element_root(&self, _position: SourcePosition) -> ControlFlow<()> {
        ControlFlow::Continue(())
    }

    /// Enumerates original element positions and stops before the next element on Break.
    fn visit_element_positions(
        &self,
        visitor: &mut dyn FnMut(SourcePosition) -> ControlFlow<()>,
    ) -> ControlFlow<()>;
}
