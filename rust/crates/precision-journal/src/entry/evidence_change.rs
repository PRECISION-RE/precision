use precision_claims::EvidenceAddress;
use precision_project_format::StoredEvidence;
use serde::{Deserialize, Serialize};

/// Stored evidence bytes an entry adds, by their address.
///
/// Evidence is add-only: an entry adds it, and no later entry, undo or revert removes or replaces it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EvidenceChange {
    address: EvidenceAddress,
    bytes: Vec<u8>,
}

impl EvidenceChange {
    /// Addition of one stored evidence file.
    #[must_use]
    pub fn added(stored: &StoredEvidence) -> Self {
        Self {
            address: stored.address(),
            bytes: stored.bytes().to_vec(),
        }
    }

    /// A newly imported file whose address is determined by the complete original bytes.
    pub(crate) fn from_bytes(bytes: &[u8]) -> Self {
        Self {
            address: StoredEvidence::address_of(bytes),
            bytes: bytes.to_vec(),
        }
    }

    /// Address of the stored bytes.
    #[must_use]
    pub const fn address(&self) -> EvidenceAddress {
        self.address
    }

    /// Stored bytes of the evidence file.
    #[must_use]
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }
}
