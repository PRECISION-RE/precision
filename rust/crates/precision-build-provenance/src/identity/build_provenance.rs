use super::{BuildInstance, ProvenanceRefusal};
use serde::{Deserialize, Serialize};

/// Eligibility of the actually compiled application build instance.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum BuildProvenance {
    /// Complete marker consumed by one trusted packaging transaction.
    Complete(BuildInstance),
    /// Ordinary analysis remains available with an explicit provenance refusal.
    Unavailable(ProvenanceRefusal),
}
