use precision_binary_model::X86Register32;

use super::ValueWidth;

/// Bytes in memory at a fixed distance from a register, or at a fixed address.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct MemoryPlace {
    /// Register that supplies the address, absent for an absolute one.
    pub base: Option<X86Register32>,
    /// Signed byte distance from the base, or the address itself.
    pub displacement: i32,
    /// Count of the bytes.
    pub width: ValueWidth,
}
