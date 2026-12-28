use super::BuildInstanceParseError;
use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Exact reason an ordinary application build lacks complete package provenance.
#[derive(Debug, Clone, PartialEq, Eq, Error, Serialize, Deserialize)]
pub enum ProvenanceRefusal {
    /// No packaging transaction supplied a compiled instance.
    #[error("packaging build input is absent")]
    AbsentInput,
    /// Packaging input violated the complete instance encoding.
    #[error("packaging build input is malformed")]
    MalformedInput(#[source] BuildInstanceParseError),
    /// This target has no qualified native package verifier.
    #[error("compiled target has no qualified package verifier")]
    UnsupportedTarget,
}
