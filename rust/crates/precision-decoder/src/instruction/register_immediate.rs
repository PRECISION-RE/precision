use bon::Builder;
use precision_binary_model::X86Register32;

/// Full-width immediate assignment to one Win32 general-purpose register.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Builder)]
pub struct RegisterImmediate {
    /// Destination register.
    pub register: X86Register32,
    /// Encoded immediate, without an inferred address interpretation.
    pub value: u32,
}
