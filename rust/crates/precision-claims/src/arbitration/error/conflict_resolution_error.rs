use crate::{
    ClaimId, ConflictId, ConflictMember, FactKey, OverrideTarget, PolicyError, SourceClass,
};
use thiserror::Error;

/// Inconsistent or unrelated action in a retained human conflict resolution.
#[derive(Debug, Error)]
pub enum ConflictResolutionError {
    /// Causal claim provenance differs from its containing review.
    #[error("resolution claim {claim} examined analysis differs from its review")]
    AnalysisMismatch {
        /// Refused human assertion.
        claim: ClaimId,
        /// Original examined review evidence.
        expected: Option<Box<crate::ExaminedAnalysis>>,
        /// Offered causal decision evidence.
        actual: Option<Box<crate::ExaminedAnalysis>>,
    },
    /// No human assertion offered by a claim action.
    #[error("resolution claim set is empty")]
    EmptyClaims,
    /// Offered assertion was already withdrawn.
    #[error("resolution claim {claim} is retracted")]
    RetractedClaim {
        /// Inactive action assertion.
        claim: ClaimId,
    },
    /// An automatic source cannot become an explicit human resolution.
    #[error("resolution claim {claim} has nonhuman source {found:?}")]
    ClaimNotHuman {
        /// Offered assertion.
        claim: ClaimId,
        /// Actual retained source class.
        found: SourceClass,
    },
    /// Offered assertion was attributed to somebody other than the reviewer.
    #[error("resolution claim {claim} attribution differs from its reviewer")]
    ClaimAttributionMismatch {
        /// Offered assertion.
        claim: ClaimId,
    },
    /// The complete affected fact was absent from the examined participants.
    #[error("resolution claim {claim} concerns an unexamined fact {fact:?}")]
    UnrelatedFact {
        /// Offered assertion.
        claim: ClaimId,
        /// Unexamined fact component.
        fact: FactKey,
    },
    /// Offered assertion lacks explicit causal predecessor metadata.
    #[error("resolution claim {claim} has no examined decision scope")]
    MissingDecision {
        /// Offered assertion.
        claim: ClaimId,
    },
    /// Offered assertion examined a different conflict identity.
    #[error("resolution claim {claim} names conflict {found}, expected {expected}")]
    ConflictMismatch {
        /// Offered assertion.
        claim: ClaimId,
        /// Examined conflict identity.
        expected: ConflictId,
        /// Offered decision's conflict identity.
        found: ConflictId,
    },
    /// Offered assertion examined another typed target or relation.
    #[error("resolution claim {claim} names an unrelated member scope")]
    MemberMismatch {
        /// Offered assertion.
        claim: ClaimId,
        /// Original disputed member.
        expected: Option<ConflictMember>,
        /// Offered decision's member.
        found: Option<ConflictMember>,
    },
    /// Offered assertion does not exactly supersede the examined participant identities.
    #[error("resolution claim {claim} names different predecessors")]
    PredecessorMismatch {
        /// Offered assertion.
        claim: ClaimId,
        /// Original participant identities.
        expected: Vec<ClaimId>,
        /// Offered predecessor identities.
        found: Vec<ClaimId>,
    },
    /// Policy action was attributed to somebody other than the reviewer.
    #[error("resolution policy attribution differs from its reviewer")]
    PolicyAttributionMismatch,
    /// Policy action targets another component or a global kind scope.
    #[error("resolution policy target {target:?} differs from the examined fact")]
    PolicyTargetMismatch {
        /// Offered policy scope.
        target: OverrideTarget,
    },
    /// Offered policy cannot combine the examined fact kind.
    #[error("resolution policy is incompatible")]
    Policy(#[from] PolicyError),
}
