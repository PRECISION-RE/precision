use precision_binary_model::InputIdentity;
use precision_claims::{EvidenceDigest, NamespaceEvidence};

use super::constants::NAMESPACE_EVIDENCE_DIGEST_DOMAIN;
use crate::{RecordError, encode_identity};

/// Content digest of a namespace evidence: the digest of its identity encoding under its own domain.
///
/// Stored bytes and their codec do not enter it, so one content has one digest whatever its record form.
///
/// # Errors
///
/// Refused identity encoding of the content.
pub fn namespace_evidence_digest(
    evidence: &NamespaceEvidence,
) -> Result<EvidenceDigest, RecordError> {
    Ok(EvidenceDigest::new(InputIdentity::of_content(
        &encode_identity(&(NAMESPACE_EVIDENCE_DIGEST_DOMAIN, evidence))?,
    )))
}
