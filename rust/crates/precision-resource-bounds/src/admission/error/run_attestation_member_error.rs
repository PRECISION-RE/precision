use crate::ResourceBound;
use precision_decimal_integer::DecimalSourceError;
use precision_wire_model::ModelProjectionError;
use thiserror::Error;

/// Typed key or value refusal in a retained run attestation.
#[derive(Debug, Error)]
pub enum RunAttestationMemberError {
    /// Original resource-name projection protocol failure.
    #[error("resource bound name projection failed")]
    Projection(#[source] precision_wire_model::ProjectionError),
    /// Decoded name does not identify a registry entry.
    #[error("unknown resource bound name has {decoded_bytes} decoded UTF-8 bytes")]
    UnknownName {
        /// Complete decoded UTF-8 byte length.
        decoded_bytes: usize,
    },
    /// Original strict decimal value refusal.
    #[error("invalid retained limit for {bound}")]
    Limit {
        /// Validated resource registry identity.
        bound: ResourceBound,
        /// Original decimal or producer-protocol failure.
        #[source]
        source: ModelProjectionError<DecimalSourceError>,
    },
}
