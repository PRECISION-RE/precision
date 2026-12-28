use precision_attribution::TrackedAttribution;
use serde::{Deserialize, Serialize};

use super::DerivedDiscard;
use crate::derived::DiscardedBaselines;

/// What a store layout lift did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StoreLayoutLift {
    /// Derived rows removed from the derived tables, the routes and the caches.
    pub discarded: DerivedDiscard,
    /// Header rows of the discarded catalogue, whose namespaces lost their trusted baseline.
    pub baselines: DiscardedBaselines,
    /// Position of the durable record of this lift among the lifts of the store, counted from one.
    pub ordinal: u64,
}

/// The durable record of one store layout lift: who lifted what, kept in the journal state table.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct StoreLayoutLiftRecord {
    /// Attribution of the operator who invoked the lift, at the tracking level of the project.
    pub(crate) lifted_by: TrackedAttribution,
    /// The refusal the lift lifted, as the open reported it.
    pub(crate) refusal: String,
    /// Derived rows removed.
    pub(crate) discarded_rows: u64,
    /// Header rows whose key names a namespace.
    pub(crate) attributed_headers: u64,
    /// Header rows whose key names no namespace.
    pub(crate) unattributable_headers: u64,
}

/// Prefix of the lift record keys in the journal state table; the ordinal as eight big-endian bytes follows it.
pub(crate) const STORE_LAYOUT_LIFT_PREFIX: &[u8] = b"store-layout-lift/";

/// The state key of the lift record at `ordinal`.
pub(crate) fn lift_record_key(ordinal: u64) -> Vec<u8> {
    STORE_LAYOUT_LIFT_PREFIX
        .iter()
        .copied()
        .chain(ordinal.to_be_bytes())
        .collect()
}
