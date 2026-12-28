use precision_binary_model::InputIdentity;

use super::claim_standing::ClaimStanding;
use crate::claims::{Claim, ClaimStatus};
use crate::policies::{Policy, Rank, SourceActivation};

/// Whether a claim takes part in arbitration, and at which rank.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Assessment {
    /// The producer retracted the claim.
    Retracted,
    /// The target input is not under analysis or the source anchor does not match the target image.
    Inapplicable,
    /// A human source control disables the applicable retained assertion.
    Disabled,
    /// The policy gives the claim no rank.
    Unranked,
    /// The claim competes at `rank`.
    Live(Rank),
}

impl Assessment {
    /// Standing of a claim that does not compete, `None` for a live claim.
    pub(super) const fn standing_out_of_play(self) -> Option<ClaimStanding> {
        match self {
            Self::Retracted => Some(ClaimStanding::Retracted),
            Self::Inapplicable => Some(ClaimStanding::Inapplicable),
            Self::Disabled => Some(ClaimStanding::Disabled),
            Self::Unranked => Some(ClaimStanding::Unranked),
            Self::Live(_) => None,
        }
    }
}

/// A claim with the outcome of the applicability gate and of the ranking.
#[derive(Debug, Clone, Copy)]
pub(super) struct AssessedClaim<'a> {
    pub(super) claim: &'a Claim,
    pub(super) assessment: Assessment,
    /// Evidence class used in ranking, independently of retained source metadata.
    pub(super) ranked_evidence: crate::EvidenceClass,
}

#[bon::bon]
impl<'a> AssessedClaim<'a> {
    /// Assesses `claim`, taken with `status`, against the inputs under analysis and the policy of its slot.
    #[builder]
    pub(super) fn new(
        claim: &'a Claim,
        status: ClaimStatus,
        policy: &Policy,
        analysed: &[InputIdentity],
    ) -> Self {
        match Self::checked(claim, status, policy, analysed, &mut || {
            Ok::<_, std::convert::Infallible>(())
        }) {
            Ok(assessed) => assessed,
            Err(never) => match never {},
        }
    }

    /// Assesses a claim while preserving the original stop inside policy and input scans.
    pub(super) fn checked<E>(
        claim: &'a Claim,
        status: ClaimStatus,
        policy: &Policy,
        analysed: &[InputIdentity],
        checkpoint: &mut impl FnMut() -> Result<(), E>,
    ) -> Result<Self, E> {
        checkpoint()?;
        let content = claim.content();
        let ranked_evidence = if content.element().type_id().is_some()
            && content.source() == crate::SourceClass::DebugInformation
            && match content.anchor() {
                Some(anchor) => !contains_input(analysed, anchor.input(), checkpoint)?,
                None => false,
            } {
            crate::EvidenceClass::Unanchored
        } else {
            content.evidence()
        };
        let assessment = if status == ClaimStatus::Retracted {
            Assessment::Retracted
        } else if match content.element().input() {
            Some(input) => !contains_input(analysed, input, checkpoint)?,
            None => false,
        } || (content.element().as_address().is_some()
            && content
                .anchor()
                .is_some_and(|anchor| !anchor.matches(content.element())))
        {
            Assessment::Inapplicable
        } else if policy.source_activation_checked(content, checkpoint)?
            == SourceActivation::Disabled
        {
            Assessment::Disabled
        } else {
            let evidence_only = match content.value() {
                crate::FactValue::DataType { assertion } => {
                    assertion.is_constraint_only()
                        || content.source() == crate::SourceClass::DynamicObservation
                }
                crate::FactValue::Prototype { .. } => {
                    content.source() == crate::SourceClass::DynamicObservation
                }
                crate::FactValue::CallingConvention { .. }
                | crate::FactValue::SwitchLayout { .. }
                | crate::FactValue::SwitchTargets { .. }
                | crate::FactValue::CrossReferences { .. }
                | crate::FactValue::CallTargets { .. }
                | crate::FactValue::Name { .. }
                | crate::FactValue::Comment { .. }
                | crate::FactValue::FunctionBoundaries { .. }
                | crate::FactValue::NoReturn { .. } => false,
            };
            if evidence_only
                || (matches!(
                    content.value(),
                    crate::FactValue::DataType { .. } | crate::FactValue::Prototype { .. }
                ) && content.element().as_address().is_some()
                    && content.source() == crate::SourceClass::DebugInformation
                    && ranked_evidence == crate::EvidenceClass::Unanchored)
            {
                return Ok(Self {
                    claim,
                    assessment: Assessment::Unranked,
                    ranked_evidence,
                });
            }
            policy
                .for_fact_checked(&content.fact(), checkpoint)?
                .rank_of_checked(content.source(), ranked_evidence, checkpoint)?
                .map_or(Assessment::Unranked, Assessment::Live)
        };
        Ok(Self {
            claim,
            assessment,
            ranked_evidence,
        })
    }
}

/// Finds one input without hiding an unbounded scan from the caller's checkpoint.
fn contains_input<E>(
    analysed: &[InputIdentity],
    wanted: InputIdentity,
    checkpoint: &mut impl FnMut() -> Result<(), E>,
) -> Result<bool, E> {
    for input in analysed {
        checkpoint()?;
        if *input == wanted {
            return Ok(true);
        }
    }
    Ok(false)
}
