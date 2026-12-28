use precision_wire_model::ProjectionError;
use thiserror::Error;

/// Refusal of a scoped canonical emission.
#[derive(Debug, Error)]
pub enum EmissionError {
    /// Original scoped protocol, acquisition or replay refusal.
    #[error("the scoped value projection refused")]
    Projection(#[source] ProjectionError),
    /// Traversal stopped before canonical emission completed.
    #[error("canonical emission stopped before completion")]
    Stopped,
    /// A 64-bit integer lies outside the safe JSON number range.
    #[error("a 64-bit integer lies outside the safe JSON number range")]
    UnsafeInteger {
        /// Whether the integer is negative.
        negative: bool,
        /// Absolute value of the integer.
        magnitude: u64,
    },
    /// A numeric value is not finite.
    #[error("a numeric value is not finite")]
    NonFiniteNumber,
    /// A finite numeric value could not be written in its canonical spelling.
    #[error("a numeric value could not be written in its canonical spelling")]
    NumberEncoding,
    /// A member replay did not repeat the first traversal of its object.
    #[error("a member replay did not repeat the first traversal of its object")]
    ReplayChanged,
    /// The emission sink refused the bytes.
    #[error("the emission sink refused the bytes")]
    Sink,
    /// The canonical form differs from the record it is compared with.
    #[error("the canonical form differs from the compared record")]
    Mismatch,
}

impl From<precision_wire_model::ProjectionVisitError<Self>> for EmissionError {
    fn from(error: precision_wire_model::ProjectionVisitError<Self>) -> Self {
        match error {
            precision_wire_model::ProjectionVisitError::Projection { source } => {
                Self::Projection(source)
            }
            precision_wire_model::ProjectionVisitError::Visitor { source } => source,
        }
    }
}
