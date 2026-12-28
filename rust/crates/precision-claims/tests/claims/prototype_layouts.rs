//! Cross-property constraints preserve independently chosen prototype components.
use super::common::Spec;
use crate::claim_fixtures::inputs::{current_input, element};
use precision_abi::{ParameterIndex, ReturnIndex};
use precision_binary_model::ElementCount;
use precision_claims::*;
use precision_types::{ParameterListKind, TypeId};
use proptest::prelude::*;

fn subject(definition: bool) -> Element {
    if definition {
        Element::Type {
            type_id: TypeId::from_digest([1; 32]),
        }
    } else {
        element(0x1000)
    }
}
fn claim(subject: Element, assertion: PrototypeAssertion) -> Claim {
    let value = if subject.type_id().is_some() {
        FactValue::DataType {
            assertion: DataTypeAssertion::Prototype { assertion },
        }
    } else {
        FactValue::Prototype { assertion }
    };
    let template = Spec::new(0x1000, value, SourceClass::HumanDecision).build();
    let content = template.content();
    Claim::new(
        ClaimContent::builder()
            .bounds(&precision_resource_bounds::ResourceBounds::default())
            .element(subject)
            .value(content.value().clone())
            .source(content.source())
            .producer(content.producer().clone())
            .attribution(content.attribution().clone())
            .evidence(content.evidence())
            .build()
            .unwrap(),
    )
}
fn parameter(subject: Element, index: u32) -> Claim {
    claim(
        subject,
        PrototypeAssertion::ParameterType {
            index: ParameterIndex::new(index),
            type_id: TypeId::from_digest([2; 32]),
        },
    )
}
fn count(subject: Element, count: u64) -> Claim {
    claim(
        subject,
        PrototypeAssertion::ParameterCount {
            count: ElementCount::new(count),
        },
    )
}
fn list(subject: Element, kind: ParameterListKind) -> Claim {
    claim(subject, PrototypeAssertion::ParameterList { kind })
}
fn run(claims: &[Claim]) -> Resolution {
    resolve(claims, &Policy::default(), &[current_input()])
}
fn layout(result: &Resolution) -> Option<&Conflict> {
    result.conflicts().iter().find(|conflict| {
        matches!(
            conflict.constraint(),
            Some(ConstraintViolation::PrototypeLayout { .. })
        )
    })
}

#[test]
fn fixed_parameter_count_constraints_keep_all_selected_components_and_support() {
    for definition in [false, true] {
        let subject = subject(definition);
        let claims = vec![
            count(subject, 1),
            list(subject, ParameterListKind::Fixed),
            parameter(subject, 0),
            parameter(subject, 1),
            parameter(subject, 4),
            claim(
                subject,
                PrototypeAssertion::ReturnType {
                    index: ReturnIndex::new(0),
                    type_id: TypeId::from_digest([2; 32]),
                },
            ),
        ];
        let result = run(&claims);
        let conflict = layout(&result).unwrap();
        let ConstraintViolation::PrototypeLayout { issues, properties } =
            conflict.constraint().unwrap()
        else {
            panic!("prototype layout");
        };
        assert_eq!(
            issues,
            &[
                PrototypeLayoutIssue::ParameterOutsideCount {
                    index: ParameterIndex::new(1),
                    count: ElementCount::new(1)
                },
                PrototypeLayoutIssue::ParameterOutsideCount {
                    index: ParameterIndex::new(4),
                    count: ElementCount::new(1)
                }
            ]
        );
        assert_eq!(properties.len(), 4);
        let mut participants = vec![
            claims[0].id(),
            claims[1].id(),
            claims[3].id(),
            claims[4].id(),
        ];
        participants.sort_unstable();
        assert_eq!(conflict.claims(), participants);
        assert_eq!(
            conflict.outcome(),
            &ConflictOutcome::Chosen {
                claims: participants
            }
        );
        for claim in &claims {
            assert_eq!(
                result.fact(&claim.content().fact()).unwrap().standings()[&claim.id()],
                ClaimStanding::Effective
            );
        }
        assert!(
            properties
                .iter()
                .all(|property| property.fact().element() == subject)
        );
        let mut reversed = claims.clone();
        reversed.reverse();
        reversed.extend(claims);
        assert_eq!(run(&reversed), result);
    }
}

#[test]
fn variadic_missing_or_tied_count_and_list_properties_do_not_establish_a_failure() {
    let subject = subject(false);
    let parameter = parameter(subject, 4);
    for claims in [
        vec![parameter.clone(), count(subject, 0)],
        vec![parameter.clone(), list(subject, ParameterListKind::Fixed)],
        vec![
            parameter.clone(),
            count(subject, 0),
            list(subject, ParameterListKind::Variadic),
        ],
        vec![
            parameter.clone(),
            count(subject, 0),
            count(subject, 5),
            list(subject, ParameterListKind::Fixed),
        ],
        vec![
            parameter,
            count(subject, 0),
            list(subject, ParameterListKind::Fixed),
            list(subject, ParameterListKind::Variadic),
        ],
    ] {
        assert!(layout(&run(&claims)).is_none());
    }
}

#[test]
fn retraction_and_parameter_ties_restore_consistency_without_erasing_other_slots() {
    let subject = subject(true);
    let parameter = parameter(subject, 0);
    let claims = vec![
        count(subject, 0),
        list(subject, ParameterListKind::Fixed),
        parameter.clone(),
    ];
    assert!(layout(&run(&claims)).is_some());
    let mut retracted = claims.clone();
    retracted.pop();
    retracted.push(parameter.clone().retracted());
    assert!(layout(&run(&retracted)).is_none());
    let mut tied = claims;
    tied.push(claim(
        subject,
        PrototypeAssertion::ParameterType {
            index: ParameterIndex::new(0),
            type_id: TypeId::from_digest([3; 32]),
        },
    ));
    assert!(layout(&run(&tied)).is_none());
}

#[test]
fn other_subjects_and_fact_families_cannot_supply_missing_prototype_components() {
    let subject = subject(false);
    let wrong_subject = element(0x2000);
    let mut claims = vec![
        parameter(subject, 0),
        count(subject, 0),
        list(wrong_subject, ParameterListKind::Fixed),
    ];
    assert!(layout(&run(&claims)).is_none());
    claims.push(
        Spec::new(
            0x1000,
            FactValue::DataType {
                assertion: DataTypeAssertion::Prototype {
                    assertion: PrototypeAssertion::ParameterList {
                        kind: ParameterListKind::Fixed,
                    },
                },
            },
            SourceClass::HumanDecision,
        )
        .build(),
    );
    assert!(layout(&run(&claims)).is_none());
}

#[test]
fn extreme_counts_preserve_the_exact_zero_based_boundary() {
    let subject = subject(false);
    for (count_value, expected) in [
        (u64::MAX, false),
        (u64::from(u32::MAX), true),
        (u64::from(u32::MAX) + 1, false),
    ] {
        let result = run(&[
            count(subject, count_value),
            list(subject, ParameterListKind::Fixed),
            parameter(subject, u32::MAX),
        ]);
        assert_eq!(layout(&result).is_some(), expected);
    }
}

proptest! {
    #[test]
    fn fixed_count_constraints_match_independent_wide_index_arithmetic(count_value in prop_oneof![any::<u32>().prop_map(u64::from),any::<u64>()],index in any::<u32>()) {
        let subject=subject(false);
        let claims=vec![count(subject,count_value),list(subject,ParameterListKind::Fixed),parameter(subject,index)];
        let result=run(&claims);
        prop_assert_eq!(layout(&result).is_some(),u128::from(index)>=u128::from(count_value));
        let mut reversed=claims; reversed.reverse();
        prop_assert_eq!(run(&reversed),result);
    }
}
