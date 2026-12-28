use precision_claims::{ClaimId, Element, FactValue, KindPolicy};

/// Human action over the exact evidence identified by a conflict review revision.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConflictResolutionChoice {
    /// Copy one complete examined participant value into a causal human decision.
    PickClaim {
        /// Identity of the original examined participant.
        claim: ClaimId,
    },
    /// Assert a corrected value for one complete examined participant fact.
    EnterValue {
        /// Subject of the corrected assertion.
        element: Element,
        /// Typed value establishing its independent fact component.
        value: FactValue,
    },
    /// Retain selected original names as aliases and supersede the examined primary contest.
    KeepAliases {
        /// Nonempty selection of original name participant identities.
        claims: Vec<ClaimId>,
    },
    /// Override policy for exactly the examined complete primary fact.
    Policy {
        /// Compatible source ranking and combiner.
        policy: KindPolicy,
    },
}
