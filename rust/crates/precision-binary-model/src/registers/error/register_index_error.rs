use thiserror::Error;

/// Register index outside the IA-32 floating-point or SIMD bank.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
#[error("x86 register index {index} exceeds the bank's last index {last}")]
pub struct RegisterIndexError {
    /// Refused index.
    pub index: u8,
    /// Last architectural index.
    pub last: u8,
}
