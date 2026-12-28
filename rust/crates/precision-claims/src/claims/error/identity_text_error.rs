use precision_wire_model::ProjectionError;
use thiserror::Error;

/// Decoded text length or traversal refusal while hashing typed identity fields.
#[derive(Debug, Error)]
pub enum IdentityTextError {
    /// The observed prefix already exceeds the declared complete length.
    #[error("identity text declares {declared_bytes} bytes but emits at least {observed_bytes}")]
    LengthExceeded {
        /// Complete length declared by the character producer.
        declared_bytes: usize,
        /// Decoded byte count at its first crossing.
        observed_bytes: usize,
    },
    /// Completed character traversal disagrees with the declared length.
    #[error("identity text declares {declared_bytes} bytes but emits {actual_bytes}")]
    LengthMismatch {
        /// Complete length declared by the character producer.
        declared_bytes: usize,
        /// Complete decoded byte count after traversal.
        actual_bytes: usize,
    },
    /// The decoded byte counter cannot represent the next scalar.
    #[error("identity text byte count {previous_bytes} plus {scalar_bytes} overflows")]
    LengthOverflow {
        /// Decoded bytes preceding the current scalar.
        previous_bytes: usize,
        /// UTF-8 bytes of the current scalar.
        scalar_bytes: usize,
    },
    /// Original checked character-producer failure.
    #[error("identity text character traversal failed")]
    Projection(#[from] ProjectionError),
}

impl IdentityTextError {
    pub(crate) fn classify(&self) -> precision_wire_model::SourceFailureClass {
        match self {
            Self::Projection(_) => precision_wire_model::SourceFailureClass::Operational,
            Self::LengthExceeded { .. }
            | Self::LengthMismatch { .. }
            | Self::LengthOverflow { .. } => precision_wire_model::SourceFailureClass::Unknown,
        }
    }
}
