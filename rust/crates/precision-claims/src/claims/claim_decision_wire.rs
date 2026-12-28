use crate::{ClaimId, ConflictId, ConflictMember};
use precision_wire_model_derive::{WireModel, WireSource};
use serde::{Deserialize, Serialize};

/// Stored causal decision fields admitted by the checked decision owner.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, WireModel, WireSource)]
#[serde(rename(serialize = "ClaimDecision"), deny_unknown_fields)]
#[wire(view = ClaimDecisionWireView)]
#[wire_source(error = ClaimDecisionWireSourceError, constructed, buffered_error = ClaimDecisionWireBufferedSourceError)]
pub struct ClaimDecisionWire {
    pub(super) conflict: ConflictId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) member: Option<ConflictMember>,
    pub(super) predecessors: Vec<ClaimId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) analysis: Option<crate::ExaminedAnalysis>,
}
