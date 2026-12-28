/// Width of an x86 near indirect memory destination.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PointerWidth {
    /// Sixteen-bit near offset.
    Bits16,
    /// Thirty-two-bit near offset.
    Bits32,
}
