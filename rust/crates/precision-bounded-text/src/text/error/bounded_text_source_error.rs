use super::TextValueError;
use precision_wire_model::{ConstructionCapacityError, ProjectionError, SourceShapeError};
use thiserror::Error;

/// Borrowed bounded-text representation, domain or producer refusal.
#[derive(Debug, Error)]
pub enum BoundedTextSourceError {
    /// A bounded text model requires decoded text.
    #[error("invalid bounded-text source representation")]
    Shape(#[from] SourceShapeError),
    /// Original kind-specific text predicate failure.
    #[error("bounded-text source validation failed")]
    Validation(#[from] TextValueError),
    /// Original projection protocol failure.
    #[error("bounded-text projection failed")]
    Projection(#[from] ProjectionError),
    /// Character production ended without a validation cause.
    #[error("bounded-text character producer stopped unexpectedly")]
    ProducerStopped,
    /// Delivered characters disagree with the provider's declared UTF-8 length.
    #[error("bounded-text producer declared {expected} UTF-8 bytes and delivered {observed}")]
    ProducerLength {
        /// Declared UTF-8 byte count.
        expected: usize,
        /// UTF-8 bytes observed before refusal.
        observed: usize,
    },
    /// Backing allocation failed after the original account admitted it.
    #[error("bounded-text backing allocation failed")]
    Allocation(#[source] std::collections::TryReserveError),
    /// The receiving construction could not retain the original text capacity.
    #[error("bounded-text construction capacity transfer failed")]
    ConstructionCapacity(#[source] ConstructionCapacityError),
}
