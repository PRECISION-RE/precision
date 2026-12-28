use precision_binary_model::InputIdentityHasher;
use precision_claims::EvidenceAddress;

use crate::EvidencePath;
use crate::constants::EVIDENCE_ADDRESS_DOMAIN;

/// One evidence file as stored: its bytes, named by the digest of those bytes under the address domain.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredEvidence {
    address: EvidenceAddress,
    bytes: Vec<u8>,
}

impl StoredEvidence {
    /// Stored file of `bytes`, named by their address.
    #[must_use]
    pub fn of_bytes(bytes: Vec<u8>) -> Self {
        Self {
            address: Self::address_of(&bytes),
            bytes,
        }
    }

    /// Address of the stored bytes: the digest of the bytes under the evidence address domain.
    #[must_use]
    pub fn address_of(bytes: &[u8]) -> EvidenceAddress {
        let mut hasher = InputIdentityHasher::new();
        hasher.update(EVIDENCE_ADDRESS_DOMAIN);
        hasher.update(bytes);
        EvidenceAddress::new(hasher.finish())
    }

    /// Address that names the stored bytes.
    #[must_use]
    pub const fn address(&self) -> EvidenceAddress {
        self.address
    }

    /// Stored bytes, canonical lines with their final newline.
    #[must_use]
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    /// Project-relative path of the stored file.
    #[must_use]
    pub fn path(&self) -> EvidencePath {
        EvidencePath::for_address(self.address)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use precision_binary_model::InputIdentity;

    #[test]
    fn streaming_the_address_preserves_the_original_domain_and_all_stored_bytes() {
        let block = [0xff; 4096];
        for bytes in [b"".as_slice(), b"{}\n", b"[]\0\n", &block] {
            let frame = [b"precision/evidence-file-address/v1\0".as_slice(), bytes].concat();
            assert_eq!(
                StoredEvidence::address_of(bytes).identity(),
                InputIdentity::of_content(&frame)
            );
        }
    }
}
