use precision_binary_model::InputIdentity;
use precision_claims::EvidenceDigest;
use serde::Serialize;

/// Evidence part of one examined term.
///
/// A current term carries the content digest of namespace evidence. A legacy term carries a digest computable from
/// an inline examined namespace, which never equals a current term, so the legacy form re-raises as superseded.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub(crate) enum EvidenceTerm {
    /// Content digest of namespace evidence.
    Current(EvidenceDigest),
    /// Digest of a legacy inline examined namespace, under the legacy domain.
    Legacy(InputIdentity),
}
