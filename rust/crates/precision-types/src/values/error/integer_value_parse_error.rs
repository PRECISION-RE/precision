use thiserror::Error;

/// Noncanonical signed integer byte representation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum IntegerValueParseError {
    /// Zero requires its explicit single zero byte.
    #[error("a canonical integer requires at least one byte")]
    Empty,
    /// Redundant sign extension is not part of a canonical value.
    #[error("integer bytes contain redundant sign extension")]
    RedundantSignExtension,
}
