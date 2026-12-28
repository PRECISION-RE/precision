use bon::Builder;
use precision_binary_model::X86Register32;

/// Full-width copy between two general-purpose registers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Builder)]
pub struct RegisterCopy {
    /// Register that receives the value.
    pub destination: X86Register32,
    /// Register that supplies the value and keeps it.
    pub source: X86Register32,
}
