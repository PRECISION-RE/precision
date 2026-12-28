use crate::{Claim, Conflict, ConflictResolutionAction, KindPolicy};
use precision_attribution::TrackedAttribution;
use serde::Deserialize;

/// Full stored review evidence admitted by the acknowledgement owner.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ConflictAcknowledgementWire {
    pub conflict: Conflict,
    pub policy: KindPolicy,
    pub claims: Vec<Claim>,
    pub reviewed_by: TrackedAttribution,
    #[serde(default)]
    pub resolution: Option<ConflictResolutionAction>,
    #[serde(default)]
    pub analysis: Option<crate::ExaminedAnalysis>,
}
