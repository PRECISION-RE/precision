use super::TypePropertySupport;
use crate::{
    Conflict, ConstraintViolation, DataLayoutIssue, DataTypeAssertion, EffectiveValue, Element,
    FactComponent, ResolvedFact, ScalarValue,
};
use precision_binary_model::BitCount;
use precision_types::{FieldIndex, FieldPresence, FieldProperty, RecordKind, TypeShape};
use std::collections::{BTreeMap, BTreeSet};

/// Structural constraints consume resolved properties without changing their chosen values.
pub(in crate::arbitration) fn layout_conflicts(facts: &[ResolvedFact]) -> Vec<Conflict> {
    let mut layouts = BTreeMap::<Element, BTreeMap<FactComponent, TypePropertySupport>>::new();
    for fact in facts {
        let EffectiveValue::DataType {
            assertion: ScalarValue::Resolved { support },
        } = fact.value()
        else {
            continue;
        };
        let Some(component) = fact.fact().component() else {
            continue;
        };
        layouts.entry(fact.fact().element()).or_default().insert(
            component,
            TypePropertySupport::builder()
                .fact(fact.fact())
                .support(support.clone())
                .build(),
        );
    }
    layouts.into_values().filter_map(layout_conflict).collect()
}

fn layout_conflict(properties: BTreeMap<FactComponent, TypePropertySupport>) -> Option<Conflict> {
    let mut issues = Vec::new();
    let mut participating = BTreeSet::new();
    let fields: BTreeSet<_> = properties
        .keys()
        .filter_map(|component| {
            if let FactComponent::Field { index, .. } = component {
                Some(*index)
            } else {
                None
            }
        })
        .collect();
    let mut ranges = Vec::new();
    let width = properties
        .get(&FactComponent::TypeSize {})
        .and_then(|property| {
            if let DataTypeAssertion::Size { bits } = property.support().value() {
                Some(*bits)
            } else {
                None
            }
        });
    for (owner, &field) in fields.iter().enumerate() {
        if field_is_absent(field, &properties) {
            continue;
        }
        let Some(offset) = field_bits(&properties, field, FieldProperty::Offset) else {
            continue;
        };
        let Some(size) = field_bits(&properties, field, FieldProperty::Size) else {
            continue;
        };
        let extent = offset.get().checked_add(size.get());
        let issue = match extent {
            None => Some(DataLayoutIssue::FieldExtentOverflow {
                field,
                offset,
                size,
            }),
            Some(end) if width.is_some_and(|width| end > width.get()) => {
                participating.insert(FactComponent::TypeSize {});
                width.map(|size| DataLayoutIssue::FieldOutsideType {
                    field,
                    end: BitCount::new(end),
                    size,
                })
            }
            Some(_) => None,
        };
        if let Some(issue) = issue {
            issues.push(issue);
            participating.extend([
                field_component(field, FieldProperty::Offset),
                field_component(field, FieldProperty::Size),
            ]);
        }
        if let Some(end) = extent {
            ranges.push((offset.get(), end, owner));
        }
    }
    overlapping_fields(
        &properties,
        &fields,
        ranges,
        &mut issues,
        &mut participating,
    );
    if issues.is_empty() {
        return None;
    }
    issues.sort_unstable();
    let properties: Vec<_> = properties
        .into_iter()
        .filter_map(|(component, property)| participating.contains(&component).then_some(property))
        .collect();
    let first = properties.first()?;
    let fact = first.fact();
    let claims: Vec<_> = properties
        .iter()
        .flat_map(|property| property.support().claims())
        .copied()
        .collect();
    Some(super::super::constraint::resolved_constraint(
        fact,
        claims,
        ConstraintViolation::DataLayout { issues, properties },
    ))
}

fn field_component(index: FieldIndex, property: FieldProperty) -> FactComponent {
    FactComponent::Field { index, property }
}
fn field_bits(
    properties: &BTreeMap<FactComponent, TypePropertySupport>,
    index: FieldIndex,
    property: FieldProperty,
) -> Option<BitCount> {
    match properties
        .get(&field_component(index, property))?
        .support()
        .value()
    {
        DataTypeAssertion::FieldOffset { bits, .. } | DataTypeAssertion::FieldSize { bits, .. } => {
            Some(*bits)
        }
        _ => None,
    }
}

fn field_is_absent(
    field: FieldIndex,
    properties: &BTreeMap<FactComponent, TypePropertySupport>,
) -> bool {
    matches!(
        properties
            .get(&field_component(field, FieldProperty::Presence))
            .map(|property| property.support().value()),
        Some(DataTypeAssertion::FieldPresence {
            presence: FieldPresence::Absent,
            ..
        })
    )
}

fn overlapping_fields(
    properties: &BTreeMap<FactComponent, TypePropertySupport>,
    fields: &BTreeSet<FieldIndex>,
    ranges: Vec<(u64, u64, usize)>,
    issues: &mut Vec<DataLayoutIssue>,
    participating: &mut BTreeSet<FactComponent>,
) {
    let shape = FactComponent::TypeShape {};
    if !matches!(
        properties
            .get(&shape)
            .map(|property| property.support().value()),
        Some(DataTypeAssertion::Shape {
            shape: TypeShape::Record {
                category: RecordKind::Structure | RecordKind::Class
            }
        })
    ) {
        return;
    }
    let labels = super::super::constraint::overlap_components(fields.len(), [ranges]);
    let mut groups = BTreeMap::<usize, Vec<FieldIndex>>::new();
    for (&field, label) in fields.iter().zip(labels) {
        groups.entry(label).or_default().push(field);
    }
    for fields in groups.into_values().filter(|fields| fields.len() > 1) {
        participating.insert(shape);
        for &field in &fields {
            participating.extend([
                field_component(field, FieldProperty::Offset),
                field_component(field, FieldProperty::Size),
            ]);
        }
        issues.push(DataLayoutIssue::OverlappingFields { fields });
    }
}
