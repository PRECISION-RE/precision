use precision_binary_model::BitCount;
use precision_wire_model::{SourceModel, SourceShapeError};
use thiserror::Error;

/// Original field failure during a validated storage source replay.
#[derive(Debug, Error)]
pub enum StorageSourceFieldError {
    /// Original typed value-width conversion failure.
    #[error("storage source width replay failed")]
    Size(#[source] <BitCount as SourceModel>::Error),
    /// The pieces member did not replay its validated sequence shape.
    #[error("storage source pieces replay has an invalid shape")]
    Pieces(#[source] SourceShapeError),
}
