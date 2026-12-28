use super::{
    boundary_support::BoundarySupport, conflict::Conflict, effective_value::EffectiveValue,
    error::ConstraintViolation, resolved_fact::ResolvedFact, scalar_value::ScalarValue,
};
use precision_binary_model::{ImageStage, InputIdentity};
use std::collections::BTreeMap;

/// Groups overlapping effective bodies without materializing every intersecting pair.
pub(super) fn boundary_conflicts(facts: &[ResolvedFact]) -> Vec<Conflict> {
    let bodies: Vec<_> = facts
        .iter()
        .filter_map(|fact| match fact.value() {
            EffectiveValue::FunctionBoundaries {
                body: ScalarValue::Resolved { support },
            } => fact
                .fact()
                .element()
                .as_address()
                .map(|element| (fact.fact(), element, support)),
            _ => None,
        })
        .collect();
    let mut ranges = BTreeMap::<(InputIdentity, ImageStage), Vec<(u64, u64, usize)>>::new();
    for (index, (_, element, support)) in bodies.iter().enumerate() {
        for range in support.value().ranges() {
            ranges
                .entry((element.input(), range.stage()))
                .or_default()
                .push((range.start().get(), range.end_exclusive(), index));
        }
    }
    let components = super::constraint::overlap_components(bodies.len(), ranges.into_values());
    let mut groups = BTreeMap::<usize, Vec<BoundarySupport>>::new();
    for ((fact, _, support), component) in bodies.into_iter().zip(components) {
        groups.entry(component).or_default().push(
            BoundarySupport::builder()
                .fact(fact)
                .support(support.clone())
                .build(),
        );
    }
    groups.into_values().filter_map(overlap_conflict).collect()
}

fn overlap_conflict(functions: Vec<BoundarySupport>) -> Option<Conflict> {
    let mut members = functions.iter();
    let first = members.next()?;
    members.next()?;
    let fact = first.fact();
    let claims: Vec<_> = functions
        .iter()
        .flat_map(|function| function.support().claims())
        .copied()
        .collect();
    Some(super::constraint::resolved_constraint(
        fact,
        claims,
        ConstraintViolation::FunctionOverlap { functions },
    ))
}
