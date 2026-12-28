/// Unsigned comparison conditions used by bounded indexed dispatch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnsignedCondition {
    /// Strictly greater than the comparison operand.
    Above,
    /// Greater than or equal to the comparison operand.
    AboveOrEqual,
    /// Strictly less than the comparison operand.
    Below,
    /// Less than or equal to the comparison operand.
    BelowOrEqual,
}

impl UnsignedCondition {
    /// The condition flags that this unsigned condition reads when its branch is decided.
    #[must_use]
    pub const fn flags_read(self) -> super::CpuFlags {
        match self {
            Self::Above | Self::BelowOrEqual => super::CpuFlags::CARRY.union(super::CpuFlags::ZERO),
            Self::AboveOrEqual | Self::Below => super::CpuFlags::CARRY,
        }
    }
}
