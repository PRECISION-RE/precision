use std::ops::ControlFlow;

use super::{SourcePosition, SourceProvider, SourceVisitor};
use crate::WireText;

/// Header of the previous value in a resumable container walk.
#[derive(Debug, Clone, Copy)]
pub struct SourceChildResume {
    /// Beginning of the value token.
    pub start: usize,
    /// End of the value token or of the opening delimiter.
    pub end: usize,
    /// Shape of an open container. Scalar values have no remaining content.
    pub container: Option<super::SourceShape>,
}

/// Original name for a resumable object member header.
pub use SourceChildResume as SourceMemberResume;

/// Raw member positions from one immutable source provider.
pub trait SourceObjectProvider: SourceProvider {
    /// Enumerates decoded names and original value positions, including duplicates.
    fn visit_member_positions(
        &self,
        visitor: &mut dyn FnMut(WireText<'_>, SourcePosition) -> ControlFlow<()>,
    ) -> ControlFlow<()>;

    /// Supports independent, ordered steps on this immutable object.
    fn can_step_members(&self) -> bool {
        false
    }

    /// Finishes the preceding value, then lends at most one next member.
    ///
    /// The caller resumes with the header supplied by the last delivery on this
    /// provider. No delivery on a successful step signals the end of the object.
    /// The original source checkpoint applies to every step.
    fn visit_next_member_position(
        &self,
        _previous: Option<SourceMemberResume>,
        _visit: &mut dyn FnMut(WireText<'_>, SourcePosition, SourceMemberResume) -> ControlFlow<()>,
    ) -> ControlFlow<()> {
        ControlFlow::Break(())
    }

    /// Whether this object can reopen a path from its verified immutable representation.
    fn can_replay_member_paths(&self) -> bool {
        false
    }

    /// Whether this checked object already knows the text leaf at the complete path.
    ///
    /// A supported path checks the original source before delivery and again if its visitor continues.
    fn has_observed_text_path(&self, _path: &[&str]) -> bool {
        false
    }

    /// Delivers a member of the same object under its original source checkpoints.
    ///
    /// The caller must have validated the declaration, including repeated fields, before
    /// selecting a path. Missing members and nonobject intermediate values deliver a null node.
    /// A provider only supports this when it can release selection state before delivery.
    fn visit_verified_member_path(
        &self,
        _path: &[&str],
        _visitor: &mut SourceVisitor<'_>,
    ) -> ControlFlow<()> {
        ControlFlow::Break(())
    }
}
