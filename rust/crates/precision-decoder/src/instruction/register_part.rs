use precision_binary_model::X86Register32;

use super::ValueWidth;

/// Low bytes of a general-purpose register.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RegisterPart {
    /// Register that holds the bytes.
    pub register: X86Register32,
    /// Count of the low bytes.
    pub width: ValueWidth,
}
