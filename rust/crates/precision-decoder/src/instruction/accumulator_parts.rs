/// Bytes of the x86 accumulator that an instruction reads or unconditionally writes.
/// Each bit represents a byte, from the least to the most significant.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct AccumulatorParts(u8);

impl AccumulatorParts {
    /// No byte.
    pub const NONE: Self = Self(0);
    /// The low byte.
    pub const AL: Self = Self(0b0001);
    /// The second byte.
    pub const AH: Self = Self(0b0010);
    /// The low word.
    pub const AX: Self = Self(0b0011);
    /// The entire 32-bit accumulator.
    pub const EAX: Self = Self(0b1111);

    /// The bytes present in either set.
    #[must_use]
    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    /// Whether every byte in `read` is present.
    #[must_use]
    pub const fn covers(self, read: Self) -> bool {
        self.0 & read.0 == read.0
    }
}
