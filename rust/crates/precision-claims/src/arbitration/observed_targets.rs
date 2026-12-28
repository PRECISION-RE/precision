use super::{
    assessed_claim::AssessedClaim,
    set::{SetResolution, resolve_set},
    value_claims::ValueClaims,
};
use crate::{
    provenance::SourceClass,
    value::{FactValue, SetAssertion, SetExtent},
};
use precision_binary_model::StageAddress;
use std::collections::BTreeSet;

/// Whether a claim of `source` witnesses the targets its open set lists.
const fn witnesses_targets(source: SourceClass) -> bool {
    matches!(
        source,
        SourceClass::DynamicObservation | SourceClass::BinaryDerivedProof
    )
}

/// Whether a target that a claim of `witness` lists in an open set refutes a closed set of `closing` that
/// leaves it out.
///
/// An observation or a proof does whatever the ranking, unless a human closed the set.
#[must_use]
pub const fn refutes_closed_set(witness: SourceClass, closing: SourceClass) -> bool {
    witnesses_targets(witness) && !matches!(closing, SourceClass::HumanDecision)
}

/// Resolves target membership while retaining original source and workspace ownership.
pub(super) fn checked_observed_targets<'claims, 'memory, 'resources, A, E>(
    group: &super::assessed_group::AssessedGroup<'_, 'claims, 'memory, 'resources, A>,
    select: impl Fn(&'claims FactValue) -> Option<&'claims SetAssertion<StageAddress>>,
    member_scope: impl Fn(StageAddress) -> crate::ConflictMember,
    checkpoint: &mut impl FnMut() -> Result<(), E>,
) -> Result<
    super::set::ScopedSetResolution<
        'claims,
        'memory,
        'resources,
        A,
        StageAddress,
        SetAssertion<StageAddress>,
    >,
    super::resolution_admission_error::ResolutionAdmissionError<E>,
>
where
    A: precision_resource_bounds::ResourceAdmission + ?Sized,
    E: std::error::Error + From<A::Error> + 'static,
{
    let claims = group.value_claims(
        &mut |claim, _| {
            let Some(targets) = select(claim.content().value()) else {
                return Ok(None);
            };
            if claim.content().source() == SourceClass::DynamicObservation
                && targets.extent() == SetExtent::Closed
            {
                Ok(None)
            } else {
                Ok(Some(targets))
            }
        },
        checkpoint,
    )?;
    super::set::ScopedSetResolution::resolve(
        group,
        claims,
        |target| Some(member_scope(*target)),
        |scope| Some(scope.address()),
        &mut |member, claims, checkpoint| {
            for proposal in claims.proposals() {
                checkpoint()?;
                if proposal.value.extent() != SetExtent::Open {
                    continue;
                }
                for entry in group.entries() {
                    checkpoint()?;
                    if entry.claim.id() != proposal.claim {
                        continue;
                    }
                    if witnesses_targets(entry.claim.content().source()) {
                        for target in proposal.value.members() {
                            checkpoint()?;
                            if target == member {
                                return Ok(true);
                            }
                        }
                    }
                    break;
                }
            }
            Ok(false)
        },
        checkpoint,
    )
}

/// Combines destination assertions with observed and byte-proven membership refutations.
pub(super) fn resolve_observed_targets<'a>(
    assessed: &[AssessedClaim<'a>],
    select: impl Fn(&'a FactValue) -> Option<&'a SetAssertion<StageAddress>>,
    member_scope: impl Fn(StageAddress) -> crate::ConflictMember,
) -> SetResolution<StageAddress> {
    let mut witnessed = BTreeSet::new();
    let claims = ValueClaims::collect(assessed, |claim| {
        let targets = select(claim.content().value())?;
        let source = claim.content().source();
        if source == SourceClass::DynamicObservation && targets.extent() == SetExtent::Closed {
            return None;
        }
        if targets.extent() == SetExtent::Open && witnesses_targets(source) {
            witnessed.extend(targets.members().iter().copied());
        }
        Some(targets)
    });
    resolve_set(
        claims,
        &witnessed,
        |target| Some(member_scope(*target)),
        |scope| Some(scope.address()),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn absence_of_target_evidence_never_certifies_an_empty_closed_set() {
        let resolution = resolve_observed_targets(
            &[],
            |_| None,
            |target| crate::ConflictMember::CallTarget { target },
        );
        assert_eq!(resolution.value.entries(), []);
        assert_eq!(resolution.value.closed_by(), []);
        assert!(resolution.standings.is_empty());
        assert_eq!(resolution.disagreements.len(), 0);
    }
}
