use thiserror::Error;

use super::IntegerValueParseError;
use precision_wire_model::{CollectionSourceError, ScalarSourceError, SourceShapeError};

/// Borrowed signed-integer source validation failure.
#[derive(Debug, Error)]
pub enum IntegerSourceError {
    /// Original projection protocol failure.
    #[error("integer source projection failed")]
    Projection(#[from] precision_wire_model::ProjectionError),
    /// Original source workspace refusal.
    #[error("integer source workspace admission refused")]
    Scratch(#[from] precision_wire_model::ScratchRefusal),
    /// The allocator refused the admitted byte buffer.
    #[error("integer source byte allocation failed")]
    Allocation(#[source] std::collections::TryReserveError),
    /// The receiving construction could not retain the original byte grant.
    #[error("integer source capacity transfer failed")]
    ConstructionCapacity(#[from] precision_wire_model::ConstructionCapacityError),
    /// A claimed typed stop did not return its original cause.
    #[error("integer source typed stop has no returned cause")]
    UnreportedTypedFailure,
    /// Wrong root representation.
    #[error("invalid integer source representation")]
    Shape(#[from] SourceShapeError),
    /// A source byte or producer protocol is invalid.
    #[error("invalid integer source byte sequence")]
    Sequence(#[from] CollectionSourceError<ScalarSourceError>),
    /// The complete valid byte sequence has a nonminimal sign prefix.
    #[error("noncanonical integer source encoding")]
    Canonical(#[from] IntegerValueParseError),
}
