use bon::Builder;

use super::X86Register32;

/// Encoded full-width immediate write relative to one general-purpose register.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Builder)]
pub struct MemoryImmediateStore {
    /// Register supplying the memory base.
    pub base: X86Register32,
    /// Signed byte displacement relative to that register.
    pub displacement: i32,
    /// Encoded immediate value, without dereferencing it.
    pub value: u32,
}
