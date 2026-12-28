use super::{SourcePosition, SourceReplay};

/// Owner-bound replay authority minted only from an enumerated source occurrence.
///
/// Public code cannot mint this authority: its constructor is private to this crate.
///
/// ```compile_fail,E0624
/// let _ = precision_wire_model::SourceReplayToken::builder();
/// ```
#[derive(Debug, bon::Builder)]
#[builder(start_fn(vis = ""), builder_type(vis = ""))]
pub struct SourceReplayToken<'source> {
    provider: &'source dyn SourceReplay,
    position: SourcePosition,
}

impl<'source> SourceReplayToken<'source> {
    pub(super) fn new(provider: &'source dyn SourceReplay, position: SourcePosition) -> Self {
        Self::builder()
            .provider(provider)
            .position(position)
            .build()
    }

    /// Whether this authority belongs to the same live sealed source scope.
    #[must_use]
    pub fn is_for(&self, provider: &dyn SourceReplay) -> bool {
        std::ptr::addr_eq(self.provider, provider)
    }

    /// Original provider-owned position.
    #[must_use]
    pub const fn position(&self) -> SourcePosition {
        self.position
    }
}
