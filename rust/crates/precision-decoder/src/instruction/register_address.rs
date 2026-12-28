use super::X86Register32;
use bon::Builder;

/// Full-width effective-address assignment using one general-purpose base register.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Builder)]
pub struct RegisterAddress {
    /// Destination register.
    pub destination: X86Register32,
    /// Register supplying the effective-address base.
    pub base: X86Register32,
    /// Signed byte displacement from the base.
    pub displacement: i32,
}
