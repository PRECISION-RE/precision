use crate::derived::DerivedError;
use crate::derived::accounting::{RowDiff, add};

/// Proposed physical row changes, with producing envelopes and attestations counted independently.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, bon::Builder)]
pub(in crate::derived::storage) struct PhysicalChanges {
    pub(in crate::derived::storage) rows: RowDiff,
    pub(in crate::derived::storage) productions_added: u64,
    pub(in crate::derived::storage) productions_removed: u64,
    pub(in crate::derived::storage) attestations: RowDiff,
}

impl PhysicalChanges {
    /// Combines disjoint source, control and release plans with checked arithmetic.
    pub(in crate::derived::storage) fn combined(self, other: Self) -> Result<Self, DerivedError> {
        Ok(Self::builder()
            .rows(self.rows.combined(other.rows)?)
            .productions_added(add(self.productions_added, other.productions_added)?)
            .productions_removed(add(self.productions_removed, other.productions_removed)?)
            .attestations(self.attestations.combined(other.attestations)?)
            .build())
    }
}
