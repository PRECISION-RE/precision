//! Cross-property layout constraints retain effective values and permit union storage.
use super::common::Spec;
use crate::claim_fixtures::inputs::current_input;
use precision_binary_model::BitCount;
use precision_claims::*;
use precision_types::{FieldIndex, FieldPresence, RecordKind, TypeShape};

fn claim(assertion: DataTypeAssertion) -> Claim {
    Spec::new(
        0x1000,
        FactValue::DataType { assertion },
        SourceClass::HumanDecision,
    )
    .build()
}
fn shape(category: RecordKind) -> Claim {
    claim(DataTypeAssertion::Shape {
        shape: TypeShape::Record { category },
    })
}
fn width(bits: u64) -> Claim {
    claim(DataTypeAssertion::Size {
        bits: BitCount::new(bits),
    })
}
fn field(index: u32, offset: u64, size: u64) -> [Claim; 2] {
    let index = FieldIndex::new(index);
    [
        claim(DataTypeAssertion::FieldOffset {
            index,
            bits: BitCount::new(offset),
        }),
        claim(DataTypeAssertion::FieldSize {
            index,
            bits: BitCount::new(size),
        }),
    ]
}
fn run(claims: &[Claim]) -> Resolution {
    resolve(claims, &Policy::default(), &[current_input()])
}
fn issues(result: &Resolution) -> Vec<&DataLayoutIssue> {
    result
        .conflicts()
        .iter()
        .filter_map(|conflict| {
            if let Some(ConstraintViolation::DataLayout { issues, .. }) = conflict.constraint() {
                Some(issues)
            } else {
                None
            }
        })
        .flatten()
        .collect()
}

#[test]
fn field_extent_and_overflow_constraints_keep_every_selected_property_and_support() {
    let mut claims = vec![width(32), shape(RecordKind::Structure)];
    claims.extend(field(0, 24, 16));
    claims.extend(field(1, u64::MAX, 1));
    let result = run(&claims);
    assert_eq!(
        issues(&result),
        [
            &DataLayoutIssue::FieldExtentOverflow {
                field: FieldIndex::new(1),
                offset: BitCount::new(u64::MAX),
                size: BitCount::new(1)
            },
            &DataLayoutIssue::FieldOutsideType {
                field: FieldIndex::new(0),
                end: BitCount::new(40),
                size: BitCount::new(32)
            }
        ]
    );
    let constraint = result
        .conflicts()
        .iter()
        .find_map(Conflict::constraint)
        .unwrap();
    let ConstraintViolation::DataLayout { properties, .. } = constraint else {
        panic!("layout evidence")
    };
    assert_eq!(properties.len(), 5);
    let participants: std::collections::BTreeSet<_> = properties
        .iter()
        .flat_map(|property| property.support().claims())
        .copied()
        .collect();
    assert_eq!(
        participants,
        claims
            .iter()
            .filter(|claim| !matches!(
                claim.content().value(),
                FactValue::DataType {
                    assertion: DataTypeAssertion::Shape { .. }
                }
            ))
            .map(Claim::id)
            .collect()
    );
    for claim in &claims {
        assert_eq!(
            result.fact(&claim.content().fact()).unwrap().standings()[&claim.id()],
            ClaimStanding::Effective
        );
    }
    assert_eq!(
        result.conflicts()[0].category(),
        ConflictCategory::ConstraintViolation
    );
}

#[test]
fn adjacent_empty_union_unknown_and_unresolved_shapes_do_not_establish_illegal_overlap() {
    let ranges: Vec<_> = [field(0, 0, 8), field(1, 8, 8), field(2, 4, 0)]
        .into_iter()
        .flatten()
        .collect();
    let mut claims = vec![shape(RecordKind::Structure), width(16)];
    claims.extend(ranges);
    assert_eq!(issues(&run(&claims)).len(), 0);
    let overlapping: Vec<_> = [field(0, 0, 16), field(1, 0, 8)]
        .into_iter()
        .flatten()
        .collect();
    for shapes in [
        vec![],
        vec![shape(RecordKind::Union)],
        vec![shape(RecordKind::Structure), shape(RecordKind::Union)],
    ] {
        let mut claims = overlapping.clone();
        claims.extend(shapes);
        assert_eq!(issues(&run(&claims)).len(), 0);
    }
}

#[test]
fn overlapping_structures_form_connected_groups_and_retraction_restores_consistency() {
    let mut claims = vec![shape(RecordKind::Class), width(64)];
    claims.extend(field(0, 0, 8));
    claims.extend(field(1, 7, 8));
    claims.extend(field(2, 14, 8));
    claims.extend(field(3, 32, 8));
    let result = run(&claims);
    assert_eq!(
        issues(&result),
        [&DataLayoutIssue::OverlappingFields {
            fields: vec![FieldIndex::new(0), FieldIndex::new(1), FieldIndex::new(2)]
        }]
    );
    let reversed: Vec<_> = claims
        .iter()
        .rev()
        .cloned()
        .chain(claims.iter().cloned())
        .collect();
    assert_eq!(result, run(&reversed));
    let retracted = claims.remove(4).retracted();
    claims.push(retracted);
    assert_eq!(issues(&run(&claims)).len(), 0);
}

#[test]
fn explicitly_absent_fields_keep_metadata_without_participating_in_layout() {
    let mut claims = vec![
        shape(RecordKind::Structure),
        width(8),
        claim(DataTypeAssertion::FieldPresence {
            index: FieldIndex::new(0),
            presence: FieldPresence::Absent,
        }),
    ];
    claims.extend(field(0, u64::MAX, 16));
    let result = run(&claims);
    assert_eq!(issues(&result).len(), 0);
    for claim in &claims {
        assert_eq!(
            result.fact(&claim.content().fact()).unwrap().standings()[&claim.id()],
            ClaimStanding::Effective
        );
    }
    let retracted = claims.remove(2).retracted();
    claims.push(retracted);
    assert_eq!(issues(&run(&claims)).len(), 1);
}

proptest::proptest! {
    #[test]
    fn checked_field_extents_match_independent_u128_arithmetic(offset in proptest::prelude::any::<u64>(), size in proptest::prelude::any::<u64>(), total in proptest::prelude::any::<u64>()) {
        let mut claims = vec![width(total)]; claims.extend(field(0, offset, size));
        let result = run(&claims);
        let expected_end = u128::from(offset) + u128::from(size);
        let constraints = issues(&result);
        proptest::prop_assert_eq!(constraints.len(), usize::from(expected_end > u128::from(total)));
        if expected_end > u128::from(u64::MAX) {
            proptest::prop_assert!(matches!(constraints[0], DataLayoutIssue::FieldExtentOverflow { .. }), "overflow retains its cause");
        } else if expected_end > u128::from(total) {
            proptest::prop_assert!(matches!(constraints[0], DataLayoutIssue::FieldOutsideType { .. }), "out-of-bounds retains its cause");
        }
    }
}
