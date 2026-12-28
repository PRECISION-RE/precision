use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::ResourceBound;

use super::ResourceLimit;

/// Consumed whole-run capacities retained separately from content identity.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct RunAttestation(BTreeMap<ResourceBound, ResourceLimit>);

impl RunAttestation {
    pub(super) fn new(bounds: impl Iterator<Item = (ResourceBound, ResourceLimit)>) -> Self {
        Self(bounds.collect())
    }

    /// Consumed whole-run resources and their capacities in registry order.
    pub fn iter(&self) -> impl Iterator<Item = (ResourceBound, ResourceLimit)> + '_ {
        self.0.iter().map(|(&bound, &limit)| (bound, limit))
    }
}
