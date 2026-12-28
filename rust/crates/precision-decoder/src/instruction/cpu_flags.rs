/// Set of the arithmetic condition flags that an instruction writes or a condition reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct CpuFlags(u8);

impl CpuFlags {
    /// The empty set, of an instruction that writes no condition flag.
    pub const NONE: Self = Self(0);
    /// The carry flag.
    pub const CARRY: Self = Self(1 << 0);
    /// The parity flag.
    pub const PARITY: Self = Self(1 << 1);
    /// The auxiliary carry flag.
    pub const AUXILIARY_CARRY: Self = Self(1 << 2);
    /// The zero flag.
    pub const ZERO: Self = Self(1 << 3);
    /// The sign flag.
    pub const SIGN: Self = Self(1 << 4);
    /// The overflow flag.
    pub const OVERFLOW: Self = Self(1 << 5);

    /// The flags of either set.
    #[must_use]
    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    /// Whether the two sets share a flag.
    #[must_use]
    pub const fn intersects(self, other: Self) -> bool {
        self.0 & other.0 != 0
    }
}
