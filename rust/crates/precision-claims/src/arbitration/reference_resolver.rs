use super::{
    assessed_claim::AssessedClaim,
    conflict_member::ConflictMember,
    effective_value::EffectiveValue,
    fact_resolution::FactResolution,
    set::{SetResolution, resolve_set},
    value_claims::ValueClaims,
};
use crate::{
    facts::FactKey,
    provenance::SourceClass,
    value::{FactValue, Membership},
};
use std::collections::BTreeSet;

/// Resolves explicit reference membership under the original account.
pub(super) fn checked_references<'claims, 'memory, 'resources, A, E>(
    group: &super::assessed_group::AssessedGroup<'_, 'claims, 'memory, 'resources, A>,
    checkpoint: &mut impl FnMut() -> Result<(), E>,
) -> Result<
    super::set::ScopedSetResolution<
        'claims,
        'memory,
        'resources,
        A,
        crate::CrossReference,
        crate::ReferenceAssertion,
    >,
    super::resolution_admission_error::ResolutionAdmissionError<E>,
>
where
    A: precision_resource_bounds::ResourceAdmission + ?Sized,
    E: std::error::Error + From<A::Error> + 'static,
{
    let claims = group.value_claims(
        &mut |claim, _| {
            let FactValue::CrossReferences { assertion } = claim.content().value() else {
                return Ok(None);
            };
            if assertion.membership() == Membership::Excluded
                && claim.content().source() != SourceClass::HumanDecision
            {
                Ok(None)
            } else {
                Ok(Some(assertion))
            }
        },
        checkpoint,
    )?;
    super::set::ScopedSetResolution::resolve(
        group,
        claims,
        |reference| {
            Some(ConflictMember::CrossReference {
                reference: *reference,
            })
        },
        |member| match member {
            ConflictMember::CrossReference { reference } => Some(reference),
            ConflictMember::CallTarget { .. } | ConflictMember::SwitchTarget { .. } => None,
        },
        &mut |_, _, checkpoint| {
            checkpoint()?;
            Ok(false)
        },
        checkpoint,
    )
}

/// Combines explicit reference memberships; only human exclusions participate.
pub(super) fn resolve_references(fact: FactKey, assessed: &[AssessedClaim<'_>]) -> FactResolution {
    let claims = ValueClaims::collect(assessed, |claim| {
        let FactValue::CrossReferences { assertion } = claim.content().value() else {
            return None;
        };
        if assertion.membership() == Membership::Excluded
            && claim.content().source() != SourceClass::HumanDecision
        {
            return None;
        }
        Some(assertion)
    });
    let SetResolution {
        value,
        standings,
        disagreements,
    } = resolve_set(
        claims,
        &BTreeSet::new(),
        |reference| {
            Some(ConflictMember::CrossReference {
                reference: *reference,
            })
        },
        |member| match member {
            ConflictMember::CrossReference { reference } => Some(reference),
            ConflictMember::CallTarget { .. } | ConflictMember::SwitchTarget { .. } => None,
        },
    );
    FactResolution {
        value: EffectiveValue::CrossReferences { references: value },
        standings,
        conflicts: disagreements
            .into_iter()
            .map(|(reference, disagreement)| {
                disagreement.into_conflict(fact, Some(ConflictMember::CrossReference { reference }))
            })
            .collect(),
    }
}
