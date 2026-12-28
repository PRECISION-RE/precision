/// Domain of the content digest of a namespace evidence, separate from every other identity digest.
pub(super) const NAMESPACE_EVIDENCE_DIGEST_DOMAIN: &str =
    "precision.review.namespace-evidence-digest.v1";

/// Fixed v1 inline cutoff in encoded bytes, independent of the project's write policy.
pub(super) const INLINE_EVIDENCE_BYTES: usize = 1 << 20;

/// Maximum elements of one typed continuation line in a split evidence record.
pub(super) const EVIDENCE_BLOCK_ITEMS: usize = 64;
