use super::{
    assessed_claim::AssessedClaim, effective_value::EffectiveValue,
    fact_resolution::FactResolution, scalar_resolution::ScalarResolution,
    scalar_value::ScalarValue, value_claims::ValueClaims, value_support::ValueSupport,
};
use crate::{ConventionAssertion, FactKey, FactValue};
use precision_abi::ValueStorage;

/// Resolves one convention component, preserving common known bits in tied locations.
pub(super) fn resolve_convention(fact: FactKey, assessed: &[AssessedClaim<'_>]) -> FactResolution {
    let claims = ValueClaims::collect(assessed, |claim| {
        let FactValue::CallingConvention { assertion } = claim.content().value() else {
            return None;
        };
        Some(assertion)
    });
    let ScalarResolution {
        value,
        standings,
        conflict,
    } = ScalarResolution::decide(fact, claims, None);
    let common_storage = common_storage(&value);
    let mut conflicts: Vec<_> = conflict.into_iter().collect();
    conflicts.extend(super::convention_consistency::proof_conflict(
        fact, &value, assessed,
    ));
    FactResolution {
        value: EffectiveValue::CallingConvention {
            assertion: value,
            common_storage,
        },
        standings,
        conflicts,
    }
}

fn common_storage(value: &ScalarValue<ConventionAssertion>) -> Option<ValueSupport<ValueStorage>> {
    let ScalarValue::Unresolved { candidates } = value else {
        return None;
    };
    let mut candidates_iter = candidates.iter();
    let mut common = candidates_iter.next()?.value().storage()?.clone();
    for candidate in candidates_iter {
        common = common.common_known(candidate.value().storage()?)?;
    }
    let mut claims: Vec<_> = candidates
        .iter()
        .flat_map(ValueSupport::claims)
        .copied()
        .collect();
    claims.sort_unstable();
    claims.dedup();
    Some(ValueSupport::builder().value(common).claims(claims).build())
}
