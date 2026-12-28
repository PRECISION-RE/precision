use super::{
    assessed_claim::AssessedClaim, conflict_member::ConflictMember,
    effective_value::EffectiveValue, fact_resolution::FactResolution,
    observed_targets::resolve_observed_targets, set::SetResolution,
};
use crate::{facts::FactKey, value::FactValue};

/// Resolves call targets under the original scoped admission.
pub(super) fn checked_call_targets<'claims, 'memory, 'resources, A, E>(
    group: &super::assessed_group::AssessedGroup<'_, 'claims, 'memory, 'resources, A>,
    checkpoint: &mut impl FnMut() -> Result<(), E>,
) -> Result<
    super::set::ScopedSetResolution<
        'claims,
        'memory,
        'resources,
        A,
        precision_binary_model::StageAddress,
        crate::SetAssertion<precision_binary_model::StageAddress>,
    >,
    super::resolution_admission_error::ResolutionAdmissionError<E>,
>
where
    A: precision_resource_bounds::ResourceAdmission + ?Sized,
    E: std::error::Error + From<A::Error> + 'static,
{
    super::observed_targets::checked_observed_targets(
        group,
        |value| match value {
            FactValue::CallTargets { targets } => Some(targets),
            _ => None,
        },
        |target| ConflictMember::CallTarget { target },
        checkpoint,
    )
}

/// Combines target membership and checks closed sets against applicable observed or proven targets.
pub(super) fn resolve_call_targets(
    fact: FactKey,
    assessed: &[AssessedClaim<'_>],
) -> FactResolution {
    let SetResolution {
        value,
        standings,
        disagreements,
    } = resolve_observed_targets(
        assessed,
        |value| {
            let FactValue::CallTargets { targets } = value else {
                return None;
            };
            Some(targets)
        },
        |target| ConflictMember::CallTarget { target },
    );
    FactResolution {
        value: EffectiveValue::CallTargets { targets: value },
        standings,
        conflicts: disagreements
            .into_iter()
            .map(|(member, disagreement)| {
                disagreement
                    .into_conflict(fact, Some(ConflictMember::CallTarget { target: member }))
            })
            .collect(),
    }
}
