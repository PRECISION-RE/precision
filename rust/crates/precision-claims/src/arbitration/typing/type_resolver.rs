use super::super::{
    assessed_claim::{AssessedClaim, Assessment},
    constraint::ConstraintEvidence,
    fact_resolution::FactResolution,
    scalar_resolution::ScalarResolution,
    value_claims::ValueClaims,
};
use crate::{
    Claim, ClaimId, ConstraintViolation, DataTypeAssertion, EffectiveValue, FactKey, FactValue,
    PrototypeAssertion, SourceClass,
};
use precision_binary_model::InputIdentity;

/// Resolves the original prototype contest before contextual constraints.
pub(in crate::arbitration) fn checked_original_prototype<'claims, 'memory, 'resources, A, E>(
    group: &super::super::assessed_group::AssessedGroup<'_, 'claims, 'memory, 'resources, A>,
    checkpoint: &mut impl FnMut() -> Result<(), E>,
) -> Result<
    super::super::scoped_fixed_fact::ScopedFixedFact<
        'claims,
        'memory,
        'resources,
        A,
        PrototypeAssertion,
    >,
    super::super::resolution_admission_error::ResolutionAdmissionError<E>,
>
where
    A: precision_resource_bounds::ResourceAdmission + ?Sized,
    E: std::error::Error + From<A::Error> + 'static,
{
    checked_original_fixed(
        group,
        &mut |claim, _| {
            Ok(match claim.content().value() {
                FactValue::Prototype { assertion } => Some(assertion),
                _ => None,
            })
        },
        checkpoint,
    )
}

/// Resolves a type shape before contextual constraints.
pub(in crate::arbitration) fn checked_original_shape<'claims, 'memory, 'resources, A, E>(
    group: &super::super::assessed_group::AssessedGroup<'_, 'claims, 'memory, 'resources, A>,
    checkpoint: &mut impl FnMut() -> Result<(), E>,
) -> Result<
    super::super::scoped_fixed_fact::ScopedFixedFact<
        'claims,
        'memory,
        'resources,
        A,
        precision_types::TypeShape,
    >,
    super::super::resolution_admission_error::ResolutionAdmissionError<E>,
>
where
    A: precision_resource_bounds::ResourceAdmission + ?Sized,
    E: std::error::Error + From<A::Error> + 'static,
{
    checked_original_fixed(
        group,
        &mut |claim, _| {
            Ok(match claim.content().value() {
                FactValue::DataType {
                    assertion: DataTypeAssertion::Shape { shape },
                } => Some(shape),
                _ => None,
            })
        },
        checkpoint,
    )
}

/// Resolves a type width before contextual constraints.
pub(in crate::arbitration) fn checked_original_size<'claims, 'memory, 'resources, A, E>(
    group: &super::super::assessed_group::AssessedGroup<'_, 'claims, 'memory, 'resources, A>,
    checkpoint: &mut impl FnMut() -> Result<(), E>,
) -> Result<
    super::super::scoped_fixed_fact::ScopedFixedFact<
        'claims,
        'memory,
        'resources,
        A,
        precision_binary_model::BitCount,
    >,
    super::super::resolution_admission_error::ResolutionAdmissionError<E>,
>
where
    A: precision_resource_bounds::ResourceAdmission + ?Sized,
    E: std::error::Error + From<A::Error> + 'static,
{
    checked_original_fixed(
        group,
        &mut |claim, _| {
            Ok(match claim.content().value() {
                FactValue::DataType {
                    assertion: DataTypeAssertion::Size { bits },
                } => Some(bits),
                _ => None,
            })
        },
        checkpoint,
    )
}

/// Ranks type widths after applying eligible numeric evidence.
pub(in crate::arbitration) fn checked_constrained_size<'claims, 'memory, 'resources, A, E>(
    group: &super::super::assessed_group::AssessedGroup<'_, 'claims, 'memory, 'resources, A>,
    analysed: &[InputIdentity],
    checkpoint: &mut impl FnMut() -> Result<(), E>,
) -> Result<
    super::super::scoped_fixed_fact::ScopedFixedFact<
        'claims,
        'memory,
        'resources,
        A,
        precision_binary_model::BitCount,
    >,
    super::super::resolution_admission_error::ResolutionAdmissionError<E>,
>
where
    A: precision_resource_bounds::ResourceAdmission + ?Sized,
    E: std::error::Error + From<A::Error> + 'static,
{
    let claims = group.value_claims(
        &mut |claim, _| {
            Ok(match claim.content().value() {
                FactValue::DataType {
                    assertion: DataTypeAssertion::Size { bits },
                } => Some(bits),
                _ => None,
            })
        },
        checkpoint,
    )?;
    let contest = claims.constrained_contest(
        &mut |bits, checkpoint| {
            let declaration = DataTypeAssertion::Size { bits: *bits };
            for entry in group.entries() {
                if !eligible_evidence(entry, false, analysed, &mut || checkpoint()).map_err(
                    super::super::resolution_admission_error::ResolutionAdmissionError::Stopped,
                )? {
                    continue;
                }
                let content = entry.claim.content();
                if let FactValue::DataType { assertion } = content.value()
                    && assertion.contradicts(&declaration)
                {
                    return Ok(true);
                }
            }
            Ok(false)
        },
        &mut |left, right, _| Ok(left.cmp(right)),
        checkpoint,
    )?;
    let scalar =
        super::super::scoped_fixed_scalar::ScopedFixedScalar::from_contest(contest, checkpoint)?;
    super::super::scoped_fixed_fact::ScopedFixedFact::from_scalar(group.fact(), scalar, checkpoint)
}

/// Ranks prototype declarations against eligible direct and type-graph evidence.
pub(in crate::arbitration) fn checked_constrained_prototype<'claims, 'memory, 'resources, A, E>(
    group: &super::super::assessed_group::AssessedGroup<'_, 'claims, 'memory, 'resources, A>,
    analysed: &[InputIdentity],
    types: &super::ScopedTypeGraph<'claims, 'memory, 'resources, A>,
    checkpoint: &mut impl FnMut() -> Result<(), E>,
) -> Result<
    super::super::scoped_fixed_fact::ScopedFixedFact<
        'claims,
        'memory,
        'resources,
        A,
        PrototypeAssertion,
    >,
    super::super::resolution_admission_error::ResolutionAdmissionError<E>,
>
where
    A: precision_resource_bounds::ResourceAdmission + ?Sized,
    E: std::error::Error + From<A::Error> + 'static,
{
    use super::super::resolution_admission_error::ResolutionAdmissionError;
    let claims = group.value_claims(
        &mut |claim, _| {
            Ok(match claim.content().value() {
                FactValue::Prototype { assertion } => Some(assertion),
                _ => None,
            })
        },
        checkpoint,
    )?;
    let contest = claims.constrained_contest(
        &mut |declaration, checkpoint| {
            for entry in group.entries() {
                if !eligible_evidence(entry, true, analysed, &mut || checkpoint())
                    .map_err(ResolutionAdmissionError::Stopped)?
                {
                    continue;
                }
                let FactValue::Prototype { assertion: proof } = entry.claim.content().value()
                else {
                    continue;
                };
                if prototype_contradicts(proof, declaration, types, &mut || checkpoint())? {
                    return Ok(true);
                }
            }
            Ok(false)
        },
        &mut |left, right, _| Ok(left.cmp(right)),
        checkpoint,
    )?;
    let scalar =
        super::super::scoped_fixed_scalar::ScopedFixedScalar::from_contest(contest, checkpoint)?;
    super::super::scoped_fixed_fact::ScopedFixedFact::from_scalar(group.fact(), scalar, checkpoint)
}

/// Ranks data declarations against direct, type-graph and integer evidence.
pub(in crate::arbitration) fn checked_constrained_data_type<'claims, 'memory, 'resources, A, E>(
    group: &super::super::assessed_group::AssessedGroup<'_, 'claims, 'memory, 'resources, A>,
    analysed: &[InputIdentity],
    types: &super::ScopedTypeGraph<'claims, 'memory, 'resources, A>,
    checkpoint: &mut impl FnMut() -> Result<(), E>,
) -> Result<
    super::super::scoped_data_type_scalar::ScopedDataTypeScalar<'claims, 'memory, 'resources, A>,
    super::super::resolution_admission_error::ResolutionAdmissionError<E>,
>
where
    A: precision_resource_bounds::ResourceAdmission + ?Sized,
    E: std::error::Error + From<A::Error> + 'static,
{
    use super::super::resolution_admission_error::ResolutionAdmissionError;
    let claims = group.value_claims(
        &mut |claim, _| {
            Ok(match claim.content().value() {
                FactValue::DataType { assertion } => Some(assertion),
                _ => None,
            })
        },
        checkpoint,
    )?;
    let contest = claims.constrained_contest(
        &mut |declaration, checkpoint| {
            for entry in group.entries() {
                if !eligible_evidence(entry, false, analysed, &mut || checkpoint())
                    .map_err(ResolutionAdmissionError::Stopped)?
                {
                    continue;
                }
                let FactValue::DataType { assertion: proof } = entry.claim.content().value() else {
                    continue;
                };
                if data_type_contradicts(proof.into(), declaration.into(), types, &mut || {
                    checkpoint()
                })? {
                    return Ok(true);
                }
            }
            Ok(false)
        },
        &mut |left, right, checkpoint| left.compare_checked(right, &mut || checkpoint()),
        checkpoint,
    )?;
    super::super::scoped_data_type_scalar::ScopedDataTypeScalar::from_contest(contest, checkpoint)
}

pub(super) fn data_type_contradicts<A, E>(
    proof: crate::value::DataTypeAssertionBorrowed<'_>,
    declaration: crate::value::DataTypeAssertionBorrowed<'_>,
    types: &super::ScopedTypeGraph<'_, '_, '_, A>,
    checkpoint: &mut impl FnMut() -> Result<(), E>,
) -> Result<bool, super::super::resolution_admission_error::ResolutionAdmissionError<E>>
where
    A: precision_resource_bounds::ResourceAdmission + ?Sized,
    E: std::error::Error + From<A::Error> + 'static,
{
    checkpoint()
        .map_err(super::super::resolution_admission_error::ResolutionAdmissionError::Stopped)?;
    if proof.contradicts(declaration) {
        return Ok(true);
    }
    if let (Some(left), Some(right)) = (proof.referenced_type(), declaration.referenced_type()) {
        let comparison = types.compare(left, right, checkpoint)?;
        if matches!(
            comparison.comparison().relation(),
            precision_types::TypeRelation::Incompatible { .. }
        ) {
            return Ok(true);
        }
    }
    if proof.fact_component() == declaration.fact_component()
        && let (Some(value), Some(type_id)) =
            (proof.observed_integer(), declaration.referenced_type())
    {
        let checked = types.check_integer(value, type_id, checkpoint)?;
        if checked.violation().is_some() {
            return Ok(true);
        }
    }
    Ok(false)
}

pub(super) fn prototype_contradicts<A, E>(
    proof: &PrototypeAssertion,
    declaration: &PrototypeAssertion,
    types: &super::ScopedTypeGraph<'_, '_, '_, A>,
    checkpoint: &mut impl FnMut() -> Result<(), E>,
) -> Result<bool, super::super::resolution_admission_error::ResolutionAdmissionError<E>>
where
    A: precision_resource_bounds::ResourceAdmission + ?Sized,
    E: std::error::Error + From<A::Error> + 'static,
{
    checkpoint()
        .map_err(super::super::resolution_admission_error::ResolutionAdmissionError::Stopped)?;
    if proof.contradicts(declaration) {
        return Ok(true);
    }
    if let (Some(left), Some(right)) = (proof.referenced_type(), declaration.referenced_type()) {
        let comparison = types.compare(left, right, checkpoint)?;
        if matches!(
            comparison.comparison().relation(),
            precision_types::TypeRelation::Incompatible { .. }
        ) {
            return Ok(true);
        }
    }
    Ok(false)
}

pub(super) fn eligible_evidence<E>(
    entry: &AssessedClaim<'_>,
    prototype: bool,
    analysed: &[InputIdentity],
    checkpoint: &mut impl FnMut() -> Result<(), E>,
) -> Result<bool, E> {
    checkpoint()?;
    let content = entry.claim.content();
    if !matches!(entry.assessment, Assessment::Live(_) | Assessment::Unranked)
        || !matches!(
            content.source(),
            SourceClass::BinaryDerivedProof | SourceClass::DynamicObservation
        )
        || (prototype && content.source() == SourceClass::DynamicObservation)
    {
        return Ok(false);
    }
    if let Some(anchor) = content.anchor() {
        for input in analysed {
            checkpoint()?;
            if *input == anchor.input() {
                return Ok(true);
            }
        }
        return Ok(false);
    }
    Ok(true)
}

fn checked_original_fixed<'claims, 'memory, 'resources, A, E, T>(
    group: &super::super::assessed_group::AssessedGroup<'_, 'claims, 'memory, 'resources, A>,
    select: &mut impl FnMut(
        &'claims Claim,
        &mut dyn FnMut() -> Result<(), E>,
    ) -> Result<Option<&'claims T>, E>,
    checkpoint: &mut impl FnMut() -> Result<(), E>,
) -> Result<
    super::super::scoped_fixed_fact::ScopedFixedFact<'claims, 'memory, 'resources, A, T>,
    super::super::resolution_admission_error::ResolutionAdmissionError<E>,
>
where
    A: precision_resource_bounds::ResourceAdmission + ?Sized,
    E: std::error::Error + From<A::Error> + 'static,
    T: super::super::fixed_scalar::FixedScalar,
{
    let claims = group.value_claims(select, checkpoint)?;
    let contest = claims.contest(&mut |left, right, _| Ok(left.cmp(right)), checkpoint)?;
    let scalar =
        super::super::scoped_fixed_scalar::ScopedFixedScalar::from_contest(contest, checkpoint)?;
    super::super::scoped_fixed_fact::ScopedFixedFact::from_scalar(group.fact(), scalar, checkpoint)
}

/// Field-wise data resolution with observations restricted to refutation evidence.
pub(in crate::arbitration) fn resolve_data_type(
    fact: FactKey,
    assessed: &[AssessedClaim<'_>],
    analysed: &[InputIdentity],
    types: &super::TypeContext,
) -> FactResolution {
    constrained(
        fact,
        assessed,
        analysed,
        |claim| {
            let FactValue::DataType { assertion } = claim.content().value() else {
                return None;
            };
            Some(assertion)
        },
        |proof, declaration| {
            proof.contradicts(declaration)
                || types.contradicts(proof.referenced_type(), declaration.referenced_type())
                || types.integer_contradicts(proof, declaration)
        },
        |declarations, evidence| {
            let (comparisons, mut definitions, mut claims) =
                types.evidence(&declarations, &evidence, DataTypeAssertion::referenced_type);
            let (integers, integer_definitions, integer_claims) =
                types.integer_evidence(&declarations, &evidence);
            definitions.extend(integer_definitions);
            definitions.sort_by_key(crate::TypePropertySupport::fact);
            definitions.dedup_by_key(|property| property.fact());
            claims.extend(integer_claims);
            (
                ConstraintViolation::DataTypeEvidence {
                    declarations,
                    evidence,
                    comparisons,
                    integers,
                    definitions,
                },
                claims,
            )
        },
        |assertion| EffectiveValue::DataType { assertion },
    )
}
/// Address-bound prototype resolution with retained byte-evidence constraints.
pub(in crate::arbitration) fn resolve_prototype(
    fact: FactKey,
    assessed: &[AssessedClaim<'_>],
    analysed: &[InputIdentity],
    types: &super::TypeContext,
) -> FactResolution {
    constrained(
        fact,
        assessed,
        analysed,
        |claim| {
            let FactValue::Prototype { assertion } = claim.content().value() else {
                return None;
            };
            Some(assertion)
        },
        |proof, declaration| {
            proof.contradicts(declaration)
                || types.contradicts(proof.referenced_type(), declaration.referenced_type())
        },
        |declarations, evidence| {
            let (comparisons, definitions, claims) = types.evidence(
                &declarations,
                &evidence,
                PrototypeAssertion::referenced_type,
            );
            (
                ConstraintViolation::PrototypeEvidence {
                    declarations,
                    evidence,
                    comparisons,
                    definitions,
                },
                claims,
            )
        },
        |assertion| EffectiveValue::Prototype { assertion },
    )
}

fn constrained<'a, T: Ord + Clone + 'a>(
    fact: FactKey,
    assessed: &[AssessedClaim<'a>],
    analysed: &[InputIdentity],
    select: impl Fn(&'a Claim) -> Option<&'a T>,
    contradicts: impl Fn(&T, &T) -> bool,
    constraint: impl FnOnce(
        Vec<crate::ValueSupport<T>>,
        Vec<crate::ValueSupport<T>>,
    ) -> (ConstraintViolation, Vec<ClaimId>),
    effective: impl FnOnce(crate::ScalarValue<T>) -> EffectiveValue,
) -> FactResolution {
    let evidence: Vec<(&T, ClaimId)> = assessed
        .iter()
        .filter_map(|entry| {
            let content = entry.claim.content();
            if (fact.kind() == crate::FactKind::Prototype
                && content.source() == SourceClass::DynamicObservation)
                || !matches!(entry.assessment, Assessment::Live(_) | Assessment::Unranked)
                || !matches!(
                    content.source(),
                    SourceClass::BinaryDerivedProof | SourceClass::DynamicObservation
                )
                || content
                    .anchor()
                    .is_some_and(|anchor| !analysed.contains(&anchor.input()))
            {
                return None;
            }
            select(entry.claim).map(|assertion| (assertion, entry.claim.id()))
        })
        .collect();
    let original = ScalarResolution::decide(fact, ValueClaims::collect(assessed, &select), None);
    let retained =
        ConstraintEvidence::collect(&original.value, evidence.iter().copied(), &contradicts);
    let ScalarResolution {
        value,
        standings,
        conflict,
    } = ScalarResolution::decide_constrained(
        fact,
        ValueClaims::collect(assessed, select),
        |value| evidence.iter().any(|(proof, _)| contradicts(proof, value)),
    );
    let mut conflicts: Vec<_> = conflict.into_iter().collect();
    if let Some(retained) = retained {
        conflicts.push(retained.into_conflict_with_context(fact, &value, constraint));
    }
    FactResolution {
        value: effective(value),
        standings,
        conflicts,
    }
}
