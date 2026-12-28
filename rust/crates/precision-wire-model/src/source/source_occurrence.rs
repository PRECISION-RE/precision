use std::ops::ControlFlow;

use super::{SourcePosition, SourceReplay, SourceReplayToken, SourceValue, SourceVisitor};

mod source_member_slots;
pub use source_member_slots::SourceMemberSlots;

/// Replayable occurrence borrowing its enclosing immutable source provider.
#[derive(Debug, Clone, Copy, bon::Builder)]
#[builder(start_fn(vis = ""), builder_type(vis = ""))]
pub struct SourceOccurrence<'source> {
    provider: &'source dyn SourceReplay,
    position: SourcePosition,
}

impl<'source> SourceOccurrence<'source> {
    pub(super) fn at(provider: &'source dyn SourceReplay, position: SourcePosition) -> Self {
        Self::builder()
            .provider(provider)
            .position(position)
            .build()
    }

    /// Acquires this complete subtree before delivering its buffered representation.
    ///
    /// # Errors
    /// Replay, capability, acquisition or checked-delivery protocol refusal.
    pub fn visit_buffered_source_root(
        self,
        visitor: &mut SourceVisitor<'_>,
    ) -> Result<ControlFlow<()>, super::BufferedSourceError> {
        super::buffered_occurrence::project_buffered_occurrence(self, visitor)
    }

    pub(super) fn visit_buffered_unchecked(
        self,
        visitor: &mut SourceVisitor<'_>,
    ) -> Result<ControlFlow<()>, super::BufferedSourceError> {
        self.provider.visit_buffered_source_position(
            SourceReplayToken::new(self.provider, self.position),
            visitor,
        )
    }

    /// Original opaque position for bounded occurrence identity.
    #[must_use]
    pub const fn position(self) -> SourcePosition {
        self.position
    }
}

impl SourceValue for SourceOccurrence<'_> {
    fn buffered_consumption(&self) -> crate::BufferedConsumption {
        self.provider.buffered_consumption()
    }

    fn inherited_normalization(&self) -> Option<crate::BufferedNormalization<'_>> {
        self.provider
            .inherited_normalization()?
            .forward(self.provider, self)
    }

    fn visit_staged_source_root(
        &self,
        visitor: &mut SourceVisitor<'_>,
    ) -> Result<ControlFlow<()>, crate::ProjectionError> {
        self.provider.visit_staged_source_position(
            SourceReplayToken::new(self.provider, self.position),
            visitor,
        )
    }

    fn visit_buffered_source_root(
        &self,
        visitor: &mut SourceVisitor<'_>,
    ) -> Result<ControlFlow<()>, super::BufferedSourceError> {
        self.visit_buffered_unchecked(visitor)
    }

    fn visit_source_root(&self, visitor: &mut SourceVisitor<'_>) -> ControlFlow<()> {
        self.provider.visit_source_position(
            SourceReplayToken::new(self.provider, self.position),
            visitor,
        )
    }
}
