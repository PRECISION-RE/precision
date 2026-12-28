use thiserror::Error;

/// Unsupported numeric value in a reproducibility identity.
#[derive(Debug, Clone, Copy, PartialEq, Error)]
pub enum IdentityNumberError {
    /// A library numeric variant has no qualified identity encoding.
    #[error("the numeric variant has no qualified identity encoding")]
    UnsupportedNumber {
        /// Exact numeric value refused by the identity owner.
        number: super::DiagnosticNumber<serde_content::Number>,
    },
    /// A NaN has no canonical numeric identity.
    #[error("NaN has no canonical numeric identity")]
    NotANumber,
    /// Positive infinity is outside the finite identity domain.
    #[error("positive infinity has no canonical numeric identity")]
    PositiveInfinity,
    /// Negative infinity is outside the finite identity domain.
    #[error("negative infinity has no canonical numeric identity")]
    NegativeInfinity,
}
