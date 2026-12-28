use precision_wire_model_derive::{WireModel, WireSource};
use serde::{Deserialize, Serialize};

use crate::field::ClientName;
use crate::record::DecisionOrigin;

/// Attribution kept by the reduced level: the client and who made the decision, a human or the LLM.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, WireModel, WireSource)]
#[serde(deny_unknown_fields)]
#[wire(view = ReducedAttributionView)]
#[wire_source(error = ReducedAttributionSourceError, constructed, borrowed, buffered_error = ReducedAttributionBufferedSourceError)]
pub struct ReducedAttribution {
    client: ClientName,
    decision_origin: DecisionOrigin,
}

impl ReducedAttribution {
    /// Reduced attribution of a change made by `client`.
    #[must_use]
    pub const fn new(client: ClientName, decision_origin: DecisionOrigin) -> Self {
        Self {
            client,
            decision_origin,
        }
    }

    /// Surface that made the change.
    #[must_use]
    pub const fn client(&self) -> &ClientName {
        &self.client
    }

    /// Who made the decision behind the change.
    #[must_use]
    pub const fn decision_origin(&self) -> DecisionOrigin {
        self.decision_origin
    }
}
