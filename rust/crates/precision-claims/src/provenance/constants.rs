//! Length limits of the provenance texts of a claim.

/// Longest producer name, in bytes.
pub(super) const MAX_PRODUCER_NAME_BYTES: usize = 128;

/// Longest producer version, in bytes.
pub(super) const MAX_PRODUCER_VERSION_BYTES: usize = 64;

/// Longest evidence detail, in bytes.
pub(super) const MAX_EVIDENCE_DETAIL_BYTES: usize = 4096;
