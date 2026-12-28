use precision_wire_model_derive::{WireModel, WireSource};
use serde::{Deserialize, Serialize};

use crate::field::ClientName;

/// Attribution kept by the minimal level: the client only.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, WireModel, WireSource)]
#[serde(deny_unknown_fields)]
#[wire(view = MinimalAttributionView)]
#[wire_source(error = MinimalAttributionSourceError, constructed, borrowed, buffered_error = MinimalAttributionBufferedSourceError)]
pub struct MinimalAttribution {
    client: ClientName,
}

impl MinimalAttribution {
    /// Minimal attribution naming `client`.
    #[must_use]
    pub const fn new(client: ClientName) -> Self {
        Self { client }
    }

    /// Surface that made the change.
    #[must_use]
    pub const fn client(&self) -> &ClientName {
        &self.client
    }
}
