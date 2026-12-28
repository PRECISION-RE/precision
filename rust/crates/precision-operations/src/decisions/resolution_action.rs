use precision_attribution::{AttributionRecord, TrackedAttribution};
use precision_claims::{
    Claim, ClaimDecision, ClaimError, ClaimId, ConflictResolutionAction, FactValue, NameRole,
    OverrideTarget, PolicyOverride,
};
use precision_journal::CurrentConflictEvidence;

use super::decision_claim;
use crate::{ConflictResolutionChoice, ConflictResolutionChoiceError, OperationError};

/// Complete context-owned action with causal scope drawn from the examined evidence.
pub(crate) fn resolution_action(
    choice: ConflictResolutionChoice,
    evidence: &CurrentConflictEvidence,
    who: &AttributionRecord,
    tracked: &TrackedAttribution,
    bounds: &precision_resource_bounds::ResourceBounds,
) -> Result<ConflictResolutionAction, OperationError> {
    let values = match choice {
        ConflictResolutionChoice::PickClaim { claim } => {
            let original = participant(evidence, claim)?;
            vec![(
                original.content().element(),
                original.content().value().clone(),
            )]
        }
        ConflictResolutionChoice::EnterValue { element, value } => vec![(element, value)],
        ConflictResolutionChoice::KeepAliases { claims } => {
            if claims.is_empty() {
                return Err(ConflictResolutionChoiceError::EmptyAliases.into());
            }
            claims
                .into_iter()
                .map(|claim| {
                    let original = participant(evidence, claim)?;
                    let FactValue::Name { name, .. } = original.content().value() else {
                        return Err(ConflictResolutionChoiceError::AliasRequiresName {
                            claim,
                            kind: original.content().value().kind(),
                        }
                        .into());
                    };
                    Ok((
                        original.content().element(),
                        FactValue::Name {
                            name: name.clone(),
                            role: NameRole::Alias,
                        },
                    ))
                })
                .collect::<Result<Vec<_>, OperationError>>()?
        }
        ConflictResolutionChoice::Policy { policy } => {
            return Ok(ConflictResolutionAction::Policy {
                decision: PolicyOverride::builder()
                    .target(OverrideTarget::Fact {
                        fact: evidence.conflict().fact(),
                    })
                    .policy(policy)
                    .decided_by(tracked.clone())
                    .build(),
            });
        }
    };
    let decision = ClaimDecision::builder()
        .conflict(evidence.conflict().id())
        .maybe_member(evidence.conflict().member())
        .predecessors(evidence.conflict().claims().to_vec())
        .maybe_analysis(evidence.analysis().cloned())
        .build()
        .map_err(ClaimError::Decision)?;
    let claims = values
        .into_iter()
        .map(|(element, value)| {
            decision_claim(
                element,
                value,
                who.decision_origin(),
                tracked,
                Some(decision.clone()),
                bounds,
            )
        })
        .collect::<Result<Vec<_>, _>>()?;
    Ok(ConflictResolutionAction::Claims { claims })
}

fn participant(
    evidence: &CurrentConflictEvidence,
    claim: ClaimId,
) -> Result<&Claim, OperationError> {
    evidence
        .claims()
        .iter()
        .find(|original| original.id() == claim)
        .ok_or_else(|| ConflictResolutionChoiceError::UnknownParticipant { claim }.into())
}
