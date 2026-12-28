use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::ResourceBound;

use super::ResourceLimit;

/// Declared per-item capacities that participate in a producer's content identity.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct IdentityBounds(BTreeMap<ResourceBound, ResourceLimit>);

impl IdentityBounds {
    pub(super) fn new(bounds: impl Iterator<Item = (ResourceBound, ResourceLimit)>) -> Self {
        Self(bounds.collect())
    }

    /// Identity resources and their capacities in registry order.
    pub fn iter(&self) -> impl Iterator<Item = (ResourceBound, ResourceLimit)> + '_ {
        self.0.iter().map(|(&bound, &limit)| (bound, limit))
    }
}
