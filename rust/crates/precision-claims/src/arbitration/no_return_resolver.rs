use super::{
    assessed_claim::AssessedClaim, effective_value::EffectiveValue,
    fact_resolution::FactResolution, scalar_resolution::ScalarResolution,
    value_claims::ValueClaims,
};
use crate::{
    facts::FactKey,
    provenance::SourceClass,
    value::{FactValue, ReturnBehavior},
};

/// Resolves the return-behavior scalar under the original grouped admission.
pub(super) fn checked_scalar<'claims, 'memory, 'resources, A, E>(
    group: &super::assessed_group::AssessedGroup<'_, 'claims, 'memory, 'resources, A>,
    checkpoint: &mut impl FnMut() -> Result<(), E>,
) -> Result<
    super::scoped_fixed_scalar::ScopedFixedScalar<'claims, 'memory, 'resources, A, ReturnBehavior>,
    super::resolution_admission_error::ResolutionAdmissionError<E>,
>
where
    A: precision_resource_bounds::ResourceAdmission + ?Sized,
    E: std::error::Error + From<A::Error> + 'static,
{
    let mut return_refutation = false;
    let claims = group.value_claims(
        &mut |claim, _| {
            let FactValue::NoReturn { behavior } = claim.content().value() else {
                return Ok(None);
            };
            let source = claim.content().source();
            if source == SourceClass::DynamicObservation
                && *behavior == ReturnBehavior::DoesNotReturn
            {
                return Ok(None);
            }
            return_refutation |= *behavior == ReturnBehavior::Returns
                && matches!(
                    source,
                    SourceClass::DynamicObservation | SourceClass::BinaryDerivedProof
                );
            Ok(Some(behavior))
        },
        checkpoint,
    )?;
    let contest = claims.refutable_contest(
        return_refutation.then_some(&ReturnBehavior::Returns),
        &mut |left, right, _| Ok(left.cmp(right)),
        checkpoint,
    )?;
    super::scoped_fixed_scalar::ScopedFixedScalar::from_contest(contest, checkpoint)
}

/// Resolves return behavior and disagreement with their original live reservations.
pub(super) fn checked_fact<'claims, 'memory, 'resources, A, E>(
    group: &super::assessed_group::AssessedGroup<'_, 'claims, 'memory, 'resources, A>,
    checkpoint: &mut impl FnMut() -> Result<(), E>,
) -> Result<
    super::scoped_fixed_fact::ScopedFixedFact<'claims, 'memory, 'resources, A, ReturnBehavior>,
    super::resolution_admission_error::ResolutionAdmissionError<E>,
>
where
    A: precision_resource_bounds::ResourceAdmission + ?Sized,
    E: std::error::Error + From<A::Error> + 'static,
{
    let scalar = checked_scalar(group, checkpoint)?;
    super::scoped_fixed_fact::ScopedFixedFact::from_scalar(group.fact(), scalar, checkpoint)
}
/// Resolve return assertions; one applicable return refutes automatic non-return claims.
pub(super) fn resolve_no_return(fact: FactKey, assessed: &[AssessedClaim<'_>]) -> FactResolution {
    let mut return_refutation = false;
    let claims = ValueClaims::collect(assessed, |claim| {
        let FactValue::NoReturn { behavior } = claim.content().value() else {
            return None;
        };
        let source = claim.content().source();
        if source == SourceClass::DynamicObservation && *behavior == ReturnBehavior::DoesNotReturn {
            return None;
        }
        return_refutation |= *behavior == ReturnBehavior::Returns
            && matches!(
                source,
                SourceClass::DynamicObservation | SourceClass::BinaryDerivedProof
            );
        Some(behavior)
    });
    let ScalarResolution {
        value,
        standings,
        conflict,
    } = ScalarResolution::decide(
        fact,
        claims,
        return_refutation.then_some(&ReturnBehavior::Returns),
    );
    FactResolution {
        value: EffectiveValue::NoReturn { behavior: value },
        standings,
        conflicts: conflict.into_iter().collect(),
    }
}
