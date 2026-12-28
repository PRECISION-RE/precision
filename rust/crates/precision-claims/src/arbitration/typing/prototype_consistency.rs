use crate::{
    Conflict, ConstraintViolation, DataTypeAssertion, EffectiveValue, Element, FactComponent,
    FactKind, PrototypeAssertion, PrototypeLayoutIssue, PrototypePropertySupport, ResolvedFact,
    ScalarValue, ValueSupport,
};
use precision_types::ParameterListKind;
use std::collections::BTreeMap;

/// Fixed prototype constraints retain every resolved component without changing arbitration.
pub(in crate::arbitration) fn prototype_conflicts(facts: &[ResolvedFact]) -> Vec<Conflict> {
    let mut prototypes =
        BTreeMap::<(Element, FactKind), BTreeMap<FactComponent, PrototypePropertySupport>>::new();
    for fact in facts {
        let Some(component) = fact.fact().component() else {
            continue;
        };
        let Some(property) = prototype_property(fact) else {
            continue;
        };
        prototypes
            .entry((fact.fact().element(), fact.fact().kind()))
            .or_default()
            .insert(component, property);
    }
    prototypes
        .into_values()
        .filter_map(prototype_conflict)
        .collect()
}

fn prototype_property(fact: &ResolvedFact) -> Option<PrototypePropertySupport> {
    let support = match fact.value() {
        EffectiveValue::Prototype {
            assertion: ScalarValue::Resolved { support },
        } => support.clone(),
        EffectiveValue::DataType {
            assertion: ScalarValue::Resolved { support },
        } => {
            let DataTypeAssertion::Prototype { assertion } = support.value() else {
                return None;
            };
            ValueSupport::builder()
                .value(*assertion)
                .claims(support.claims().to_vec())
                .build()
        }
        _ => return None,
    };
    Some(
        PrototypePropertySupport::builder()
            .fact(fact.fact())
            .support(support)
            .build(),
    )
}

fn prototype_conflict(
    mut properties: BTreeMap<FactComponent, PrototypePropertySupport>,
) -> Option<Conflict> {
    let count_property = properties.remove(&FactComponent::ParameterCount {})?;
    let PrototypeAssertion::ParameterCount { count } = count_property.support().value() else {
        return None;
    };
    let count = *count;
    let list_property = properties.remove(&FactComponent::ParameterList {})?;
    if !matches!(
        list_property.support().value(),
        PrototypeAssertion::ParameterList {
            kind: ParameterListKind::Fixed
        }
    ) {
        return None;
    }
    let mut issues = Vec::new();
    let mut participants = Vec::new();
    for property in properties.into_values() {
        if let PrototypeAssertion::ParameterType { index, .. } = property.support().value()
            && u64::from(index.get()) >= count.get()
        {
            issues.push(PrototypeLayoutIssue::ParameterOutsideCount {
                index: *index,
                count,
            });
            participants.push(property);
        }
    }
    if issues.is_empty() {
        return None;
    }
    participants.extend([count_property, list_property]);
    participants.sort_by_key(PrototypePropertySupport::fact);
    let fact = participants.first()?.fact();
    let claims = participants
        .iter()
        .flat_map(|property| property.support().claims())
        .copied()
        .collect();
    Some(super::super::constraint::resolved_constraint(
        fact,
        claims,
        ConstraintViolation::PrototypeLayout {
            issues,
            properties: participants,
        },
    ))
}
