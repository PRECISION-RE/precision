use super::CacheIdentity;
use bon::Builder;
use precision_binary_model::InputIdentity;
use serde::{Deserialize, Serialize};

/// Derived namespace bound to the catalogue incarnation and the witness of the inputs its analysis read.
///
/// A stored report is eligible exactly when its identity, its catalogue incarnation and its witness are equal to
/// the key's. The canonical generation and the derived revision are not part of the key.
/// Cache loss never changes canonical claims.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Builder, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CacheKey {
    identity: CacheIdentity,
    incarnation: InputIdentity,
    witness: InputIdentity,
}

impl CacheKey {
    /// Exact input, producer and configuration namespace.
    #[must_use]
    pub const fn identity(&self) -> &CacheIdentity {
        &self.identity
    }

    /// Identity of the catalogue the report is eligible under.
    #[must_use]
    pub const fn incarnation(&self) -> InputIdentity {
        self.incarnation
    }

    /// Witness of the snapshot-derived inputs the analysis read.
    #[must_use]
    pub const fn witness(&self) -> InputIdentity {
        self.witness
    }
}
