use precision_claims::{Claim, ClaimId, ClaimOwner};

/// One edit of the claims of an entity.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClaimEdit {
    /// Puts the claim in the file with its status; a claim already there is replaced.
    Assert(Box<Claim>),
    /// Asserts a claim and retracts its owner's active decisions in its exact replacement scope.
    ReplaceOwned(Box<Claim>),
    /// Retracts the claim of the file with that identifier; the claim stays in the file.
    Retract(ClaimId),
    /// Retracts only an assertion of the supplied recorded owner.
    RetractOwned {
        /// Claim to retain with retracted status.
        id: ClaimId,
        /// Required recorded ownership tuple.
        owner: Box<ClaimOwner>,
    },
}

impl ClaimEdit {
    /// The edit that puts `claim` in the file.
    #[must_use]
    pub fn assert(claim: Claim) -> Self {
        Self::Assert(Box::new(claim))
    }

    /// Atomic owner-scoped decision, retaining comments, aliases and unrelated reference edges.
    #[must_use]
    pub fn replace_owned(claim: Claim) -> Self {
        Self::ReplaceOwned(Box::new(claim))
    }

    /// Retraction checked against `owner` inside the journal write transaction.
    #[must_use]
    pub fn retract_owned(id: ClaimId, owner: ClaimOwner) -> Self {
        Self::RetractOwned {
            id,
            owner: Box::new(owner),
        }
    }

    /// The edit that retracts the claim `id`.
    #[must_use]
    pub const fn retract(id: ClaimId) -> Self {
        Self::Retract(id)
    }
}
