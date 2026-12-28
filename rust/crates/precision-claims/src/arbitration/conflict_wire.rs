use super::{ConflictCategory, ConflictId, ConflictMember, ConflictOutcome, ConstraintViolation};
use crate::{ClaimId, FactKey};
use serde::Deserialize;

/// Stored arbitration snapshot admitted by the conflict owner.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ConflictWire {
    pub id: ConflictId,
    pub fact: FactKey,
    pub category: ConflictCategory,
    pub outcome: ConflictOutcome,
    pub claims: Vec<ClaimId>,
    pub constraint: Option<ConstraintViolation>,
    pub member: Option<ConflictMember>,
}
