use bon::Builder;
use precision_claims::ClaimId;

use super::claim_state::ClaimState;

/// A claim one side deleted and the other changed; the merge kept it in its changed state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Builder)]
pub struct MergeConflict {
    claim: ClaimId,
    base: ClaimState,
    ours: ClaimState,
    theirs: ClaimState,
}

impl MergeConflict {
    /// The claim.
    #[must_use]
    pub const fn claim(&self) -> ClaimId {
        self.claim
    }

    /// State of the claim in the common ancestor.
    #[must_use]
    pub const fn base(&self) -> ClaimState {
        self.base
    }

    /// State of the claim on our side.
    #[must_use]
    pub const fn ours(&self) -> ClaimState {
        self.ours
    }

    /// State of the claim on their side.
    #[must_use]
    pub const fn theirs(&self) -> ClaimState {
        self.theirs
    }

    /// The same conflict seen from the other side.
    #[must_use]
    pub const fn swapped(self) -> Self {
        Self {
            ours: self.theirs,
            theirs: self.ours,
            ..self
        }
    }
}
