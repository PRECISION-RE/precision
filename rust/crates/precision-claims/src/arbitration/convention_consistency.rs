use super::{
    assessed_claim::{AssessedClaim, Assessment},
    conflict::Conflict,
    constraint::ConstraintEvidence,
    error::ConstraintViolation,
    scalar_value::ScalarValue,
};
use crate::{ConventionAssertion, FactKey, FactValue, SourceClass};

/// Byte-derived ABI evidence remains a constraint independently of its policy rank.
pub(super) fn proof_conflict(
    fact: FactKey,
    value: &ScalarValue<ConventionAssertion>,
    assessed: &[AssessedClaim<'_>],
) -> Option<Conflict> {
    let proofs = assessed.iter().filter_map(|entry| {
        if !matches!(entry.assessment, Assessment::Live(_) | Assessment::Unranked)
            || entry.claim.content().source() != SourceClass::BinaryDerivedProof
        {
            return None;
        }
        let FactValue::CallingConvention { assertion } = entry.claim.content().value() else {
            return None;
        };
        Some((assertion, entry.claim.id()))
    });
    ConstraintEvidence::collect(value, proofs, ConventionAssertion::contradicts).map(|evidence| {
        evidence.into_conflict(fact, value, |effective, proofs| {
            ConstraintViolation::CallingConventionProof { effective, proofs }
        })
    })
}
