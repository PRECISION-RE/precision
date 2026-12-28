use crate::{
    Claim, ClaimStatus, Conflict, ConflictResolutionError, OverrideTarget, PolicyOverride,
    SourceClass,
};
use precision_attribution::TrackedAttribution;
use serde::{Deserialize, Serialize};

/// Complete attributed action retained beside the immutable evidence it examined.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum ConflictResolutionAction {
    /// Explicit causal human assertions; every original participant remains retained.
    Claims {
        /// Complete active human assertions with examined predecessor scope.
        claims: Vec<Claim>,
    },
    /// Human policy decision for the complete examined fact component.
    Policy {
        /// Complete policy and original decider attribution.
        decision: PolicyOverride,
    },
}

impl ConflictResolutionAction {
    pub(crate) fn canonicalize(mut self) -> Self {
        if let Self::Claims { claims } = &mut self {
            claims.sort_unstable_by_key(Claim::id);
            claims.dedup_by_key(|claim| claim.id());
        }
        self
    }

    pub(crate) fn validate_for(
        &self,
        conflict: &Conflict,
        originals: &[Claim],
        reviewer: &TrackedAttribution,
        analysis: Option<&crate::ExaminedAnalysis>,
    ) -> Result<(), ConflictResolutionError> {
        match self {
            Self::Claims { claims } => {
                if claims.is_empty() {
                    return Err(ConflictResolutionError::EmptyClaims);
                }
                for claim in claims {
                    Self::validate_claim(claim, conflict, originals, reviewer, analysis)?;
                }
            }
            Self::Policy { decision } => {
                if decision.decided_by() != reviewer {
                    return Err(ConflictResolutionError::PolicyAttributionMismatch);
                }
                if *decision.target()
                    != (OverrideTarget::Fact {
                        fact: conflict.fact(),
                    })
                {
                    return Err(ConflictResolutionError::PolicyTargetMismatch {
                        target: *decision.target(),
                    });
                }
                decision.policy().validate_for(conflict.fact().kind())?;
            }
        }
        Ok(())
    }

    fn validate_claim(
        claim: &Claim,
        conflict: &Conflict,
        originals: &[Claim],
        reviewer: &TrackedAttribution,
        analysis: Option<&crate::ExaminedAnalysis>,
    ) -> Result<(), ConflictResolutionError> {
        let id = claim.id();
        let content = claim.content();
        if claim.status() != ClaimStatus::Active {
            return Err(ConflictResolutionError::RetractedClaim { claim: id });
        }
        if content.source() != SourceClass::HumanDecision {
            return Err(ConflictResolutionError::ClaimNotHuman {
                claim: id,
                found: content.source(),
            });
        }
        if content.attribution() != reviewer {
            return Err(ConflictResolutionError::ClaimAttributionMismatch { claim: id });
        }
        if !originals
            .iter()
            .any(|original| original.content().fact() == content.fact())
        {
            return Err(ConflictResolutionError::UnrelatedFact {
                claim: id,
                fact: content.fact(),
            });
        }
        let decision = content
            .decision()
            .ok_or(ConflictResolutionError::MissingDecision { claim: id })?;
        if !crate::ExaminedAnalysis::same_optional_evidence(decision.analysis(), analysis) {
            return Err(ConflictResolutionError::AnalysisMismatch {
                claim: id,
                expected: analysis.cloned().map(Box::new),
                actual: decision.analysis().cloned().map(Box::new),
            });
        }
        if decision.conflict() != conflict.id() {
            return Err(ConflictResolutionError::ConflictMismatch {
                claim: id,
                expected: conflict.id(),
                found: decision.conflict(),
            });
        }
        if decision.member() != conflict.member() {
            return Err(ConflictResolutionError::MemberMismatch {
                claim: id,
                expected: conflict.member(),
                found: decision.member(),
            });
        }
        if decision.predecessors() != conflict.claims() {
            return Err(ConflictResolutionError::PredecessorMismatch {
                claim: id,
                expected: conflict.claims().to_vec(),
                found: decision.predecessors().to_vec(),
            });
        }
        Ok(())
    }
}
