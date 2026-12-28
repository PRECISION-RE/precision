use super::{
    assessed_claim::AssessedClaim, effective_value::EffectiveValue,
    fact_resolution::FactResolution, scalar_resolution::ScalarResolution,
    value_claims::ValueClaims,
};
use crate::{facts::FactKey, value::FactValue};

/// Resolves function bodies and disagreement under the original group admission.
pub(super) fn checked_fact<'claims, 'memory, 'resources, A, E>(
    group: &super::assessed_group::AssessedGroup<'_, 'claims, 'memory, 'resources, A>,
    checkpoint: &mut impl FnMut() -> Result<(), E>,
) -> Result<
    super::scoped_function_fact::ScopedFunctionFact<'claims, 'memory, 'resources, A>,
    super::resolution_admission_error::ResolutionAdmissionError<E>,
>
where
    A: precision_resource_bounds::ResourceAdmission + ?Sized,
    E: std::error::Error + From<A::Error> + 'static,
{
    let contest = checked_contest(group, checkpoint)?;
    let scalar =
        super::scoped_function_scalar::ScopedFunctionScalar::from_contest(contest, checkpoint)?;
    super::scoped_function_fact::ScopedFunctionFact::from_scalar(group.fact(), scalar, checkpoint)
}

/// Ranks function bodies with checkpoints inside their canonical range comparison.
pub(super) fn checked_contest<'claims, 'memory, 'resources, A, E>(
    group: &super::assessed_group::AssessedGroup<'_, 'claims, 'memory, 'resources, A>,
    checkpoint: &mut impl FnMut() -> Result<(), E>,
) -> Result<
    super::checked_value_contest::CheckedValueContest<
        'claims,
        'memory,
        'resources,
        A,
        crate::FunctionBody,
    >,
    super::resolution_admission_error::ResolutionAdmissionError<E>,
>
where
    A: precision_resource_bounds::ResourceAdmission + ?Sized,
    E: std::error::Error + From<A::Error> + 'static,
{
    let claims = group.value_claims(
        &mut |claim, _| {
            Ok(match claim.content().value() {
                FactValue::FunctionBoundaries { body } => Some(body),
                _ => None,
            })
        },
        checkpoint,
    )?;
    claims.contest(
        &mut |left, right, checkpoint| left.compare_checked(right, checkpoint),
        checkpoint,
    )
}

/// Resolves competing function bodies independently at one entry.
pub(super) fn resolve_boundaries(fact: FactKey, assessed: &[AssessedClaim<'_>]) -> FactResolution {
    let claims = ValueClaims::collect(assessed, |claim| match claim.content().value() {
        FactValue::FunctionBoundaries { body } => Some(body),
        _ => None,
    });
    let ScalarResolution {
        value,
        standings,
        conflict,
    } = ScalarResolution::decide(fact, claims, None);
    FactResolution {
        value: EffectiveValue::FunctionBoundaries { body: value },
        standings,
        conflicts: conflict.into_iter().collect(),
    }
}
