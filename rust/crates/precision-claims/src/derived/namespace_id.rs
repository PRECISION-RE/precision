use precision_binary_model::InputIdentity;
use precision_wire_model_derive::{WireModel, WireSource};
use serde::{Deserialize, Serialize};

/// Semantic identity of a recipe and its scope, independent of executions and realisation.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    Serialize,
    Deserialize,
    WireModel,
    WireSource,
)]
#[serde(transparent)]
#[wire(view = NamespaceIdView)]
#[wire_source(error = NamespaceIdSourceError, constructed, buffered_error = NamespaceIdBufferedSourceError)]
pub struct NamespaceId(InputIdentity);

impl NamespaceId {
    /// Namespace identified by the complete attested recipe digest.
    #[must_use]
    pub const fn new(identity: InputIdentity) -> Self {
        Self(identity)
    }

    /// Complete recipe digest.
    #[must_use]
    pub const fn identity(self) -> InputIdentity {
        self.0
    }

    /// Borrows the complete recipe digest from this namespace.
    #[must_use]
    pub const fn identity_ref(&self) -> &InputIdentity {
        &self.0
    }
}
