use precision_claims::ClaimId;
use precision_journal::Sequence;

/// What recording a change gave: the claim it is about and the position it took in the journal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChangeReceipt {
    claim: Option<ClaimId>,
    sequence: Sequence,
}

#[bon::bon]
impl ChangeReceipt {
    /// A receipt for the change at `sequence`, about `claim` when it is about one.
    #[must_use]
    #[builder]
    pub fn new(claim: Option<ClaimId>, sequence: Sequence) -> Self {
        Self { claim, sequence }
    }

    /// Single claim the change identifies; `None` for policy, review and multiple-claim actions.
    #[must_use]
    pub const fn claim(&self) -> Option<ClaimId> {
        self.claim
    }

    /// The entry of the journal that holds the change; for a change that altered nothing, the last entry.
    #[must_use]
    pub const fn sequence(&self) -> Sequence {
        self.sequence
    }
}
