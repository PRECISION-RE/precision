use crate::{
    ClaimId, Conflict, ConflictCategory, ConflictId, ConflictOutcome, ConstraintViolation, FactKey,
};

/// Structural failure preserving every resolved participant and its stable conflict identity.
pub(in crate::arbitration) fn resolved_constraint(
    fact: FactKey,
    mut claims: Vec<ClaimId>,
    constraint: ConstraintViolation,
) -> Conflict {
    claims.sort_unstable();
    claims.dedup();
    let category = ConflictCategory::ConstraintViolation;
    Conflict::builder()
        .id(ConflictId::derive(&fact, category, &claims))
        .fact(fact)
        .category(category)
        .outcome(ConflictOutcome::Chosen {
            claims: claims.clone(),
        })
        .claims(claims)
        .constraint(constraint)
        .build()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn structural_participants_remain_chosen_in_canonical_order() {
        let fact = FactKey::builder()
            .element(crate::Element::Type {
                type_id: precision_types::TypeId::from_digest([1; 32]),
            })
            .kind(crate::FactKind::DataType)
            .build();
        let first = ClaimId::from_digest([1; 32]);
        let second = ClaimId::from_digest([2; 32]);
        let constraint = ConstraintViolation::DataLayout {
            issues: Vec::new(),
            properties: Vec::new(),
        };
        let conflict = resolved_constraint(fact, vec![second, first, second], constraint.clone());
        assert_eq!(conflict.claims(), &[first, second]);
        assert_eq!(
            conflict.outcome(),
            &ConflictOutcome::Chosen {
                claims: vec![first, second]
            }
        );
        assert_eq!(conflict.constraint(), Some(&constraint));
        assert_eq!(
            conflict,
            resolved_constraint(fact, vec![first, second], constraint)
        );
    }
}
