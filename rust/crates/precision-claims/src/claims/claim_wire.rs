use precision_wire_model_derive::{WireModel, WireSource};
use serde::{Deserialize, Serialize};

use super::claim_content::ClaimContent;
use super::claim_id::ClaimId;
use super::claim_status::ClaimStatus;

/// Fields of a claim as stored, before the identifier is checked against the content.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, WireModel, WireSource)]
#[serde(rename = "Claim", deny_unknown_fields)]
#[wire(view = ClaimWireView)]
#[wire_source(error = ClaimWireSourceError, constructed, borrowed, buffered_error = ClaimWireBufferedSourceError)]
pub struct ClaimWire {
    pub(super) id: ClaimId,
    pub(super) content: ClaimContent,
    pub(super) status: ClaimStatus,
}
