use super::{
    assessed_claim::AssessedClaim, conflict_member::ConflictMember,
    effective_value::EffectiveValue, fact_resolution::FactResolution,
    observed_targets::resolve_observed_targets, scalar_resolution::ScalarResolution,
    set::SetResolution, value_claims::ValueClaims,
};
use crate::{facts::FactKey, value::FactValue};

/// Resolves switch targets under the original scoped admission.
pub(super) fn checked_switch_targets<'claims, 'memory, 'resources, A, E>(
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
            FactValue::SwitchTargets { targets } => Some(targets),
            _ => None,
        },
        |target| ConflictMember::SwitchTarget { target },
        checkpoint,
    )
}

/// Resolves a switch layout and disagreement under the original group admission.
pub(super) fn checked_layout<'claims, 'memory, 'resources, A, E>(
    group: &super::assessed_group::AssessedGroup<'_, 'claims, 'memory, 'resources, A>,
    checkpoint: &mut impl FnMut() -> Result<(), E>,
) -> Result<
    super::scoped_fixed_fact::ScopedFixedFact<'claims, 'memory, 'resources, A, crate::SwitchLayout>,
    super::resolution_admission_error::ResolutionAdmissionError<E>,
>
where
    A: precision_resource_bounds::ResourceAdmission + ?Sized,
    E: std::error::Error + From<A::Error> + 'static,
{
    let claims = group.value_claims(
        &mut |claim, _| {
            Ok(match claim.content().value() {
                FactValue::SwitchLayout { layout } => Some(layout),
                _ => None,
            })
        },
        checkpoint,
    )?;
    let contest = claims.contest(&mut |left, right, _| Ok(left.cmp(right)), checkpoint)?;
    let scalar = super::scoped_fixed_scalar::ScopedFixedScalar::from_contest(contest, checkpoint)?;
    super::scoped_fixed_fact::ScopedFixedFact::from_scalar(group.fact(), scalar, checkpoint)
}

/// Resolves table interpretations independently of retained switch destinations.
pub(super) fn resolve_switch_layout(
    fact: FactKey,
    assessed: &[AssessedClaim<'_>],
) -> FactResolution {
    let claims = ValueClaims::collect(assessed, |claim| {
        let FactValue::SwitchLayout { layout } = claim.content().value() else {
            return None;
        };
        Some(layout)
    });
    let ScalarResolution {
        value,
        standings,
        conflict,
    } = ScalarResolution::decide(fact, claims, None);
    FactResolution {
        value: EffectiveValue::SwitchLayout { layout: value },
        standings,
        conflicts: conflict.into_iter().collect(),
    }
}

/// Combines switch destination membership with observation and proof refutations.
pub(super) fn resolve_switch_targets(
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
            let FactValue::SwitchTargets { targets } = value else {
                return None;
            };
            Some(targets)
        },
        |target| ConflictMember::SwitchTarget { target },
    );
    FactResolution {
        value: EffectiveValue::SwitchTargets { targets: value },
        standings,
        conflicts: disagreements
            .into_iter()
            .map(|(target, disagreement)| {
                disagreement.into_conflict(fact, Some(ConflictMember::SwitchTarget { target }))
            })
            .collect(),
    }
}
