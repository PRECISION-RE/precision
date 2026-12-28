use std::collections::BTreeSet;

use precision_binary_model::VirtualAddress;
use precision_claims::ClaimId;

use crate::query::RowSupport;

/// The coverage effective claims give one function entry, over every fact of either stage.
#[derive(Debug, Default)]
pub(in crate::query) struct ClaimedCoverage {
    /// Distinct bodies claims assert, as runtime ranges of start and length.
    pub(in crate::query) bodies: BTreeSet<Vec<(VirtualAddress, u64)>>,
    pub(in crate::query) claims: BTreeSet<ClaimId>,
    /// Whether one fact ties.
    pub(in crate::query) tied: bool,
}

impl ClaimedCoverage {
    /// Claimed when every claim agrees on one body, contested otherwise.
    pub(in crate::query) fn support(&self) -> RowSupport {
        if self.tied || self.bodies.len() > 1 {
            RowSupport::Contested
        } else {
            RowSupport::Claimed
        }
    }

    /// Whether any asserted body holds `address`.
    pub(in crate::query) fn holds(&self, address: VirtualAddress) -> bool {
        self.bodies
            .iter()
            .flatten()
            .any(|&(start, length)| address >= start && address.get() - start.get() < length)
    }
}
