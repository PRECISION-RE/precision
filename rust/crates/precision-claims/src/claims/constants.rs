//! Constants of the claim model.

/// Domain separator of the claim identifier; the format of the hashed encoding.
pub(super) const CLAIM_ID_DOMAIN: &str = "precision.claim-id.1";

/// Optional causal human-decision extension in the claim identity encoding.
pub(super) const CLAIM_DECISION_TAG: &str = "human_resolution";

/// Domain separator of the conflict identifier; the format of the hashed encoding.
pub(crate) const CONFLICT_ID_DOMAIN: &str = "precision.conflict-id.1";
