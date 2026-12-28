/// Opaque position interpreted only by its source replay provider.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SourcePosition(usize);

impl SourcePosition {
    /// Provider-defined stable position within one immutable source.
    #[must_use]
    pub const fn new(position: usize) -> Self {
        Self(position)
    }

    /// Original provider-defined position.
    #[must_use]
    pub const fn value(self) -> usize {
        self.0
    }
}
