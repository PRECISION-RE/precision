use precision_claims::EvidenceAddress;
use serde::{Deserialize, Serialize};

/// Ordered chunk addresses of one evidence set: the root record that a reference names.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EvidenceRoot {
    chunks: Vec<EvidenceAddress>,
}

impl EvidenceRoot {
    /// Root listing the chunk addresses in record order.
    #[must_use]
    pub const fn new(chunks: Vec<EvidenceAddress>) -> Self {
        Self { chunks }
    }

    /// Chunk addresses in record order.
    #[must_use]
    pub fn chunks(&self) -> &[EvidenceAddress] {
        &self.chunks
    }
}
