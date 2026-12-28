//! Cross-entry overlap constraints preserve every effective body and its support.
use crate::claim_fixtures::inputs::{current_input, other_input};
use crate::common::{Spec, runtime_body};
use precision_binary_model::{FileOffset, StageAddress, StageRange};
use precision_claims::{
    Claim, ClaimContent, ClaimStanding, ConflictCategory, ConflictOutcome, ConstraintViolation,
    EffectiveValue, Element, FactValue, FunctionBody, Policy, Resolution, ScalarValue, SourceClass,
    resolve,
};
use proptest::prelude::*;
use std::collections::{BTreeSet, VecDeque};

fn function(entry: u64, ranges: &[(u64, u64)]) -> Spec {
    Spec::new(
        entry,
        FactValue::FunctionBoundaries {
            body: runtime_body(ranges),
        },
        SourceClass::HumanDecision,
    )
}

fn run(claims: &[Claim]) -> Resolution {
    resolve(claims, &Policy::default(), &[current_input()])
}

fn groups(resolution: &Resolution) -> Vec<BTreeSet<u64>> {
    let mut groups: Vec<_> = resolution
        .conflicts()
        .iter()
        .filter_map(|conflict| {
            let ConstraintViolation::FunctionOverlap { functions } = conflict.constraint()? else {
                return None;
            };
            Some(
                functions
                    .iter()
                    .map(|function| function.fact().element().address().unwrap().get())
                    .collect(),
            )
        })
        .collect();
    groups.sort();
    groups
}

#[test]
fn shared_tails_raise_one_constraint_without_displacing_either_human_body() {
    let claims = [
        function(0x1000, &[(0x1000, 8), (0x3000, 4)]).build(),
        function(0x2000, &[(0x2000, 8), (0x3000, 4)]).build(),
    ];
    let result = run(&claims);
    let [conflict] = result.conflicts() else {
        panic!("one shared-tail constraint")
    };
    assert_eq!(conflict.category(), ConflictCategory::ConstraintViolation);
    assert!(conflict.category().interrupts_by_default());
    let ConstraintViolation::FunctionOverlap { functions } = conflict.constraint().unwrap() else {
        panic!("shared-tail constraint carries overlap evidence")
    };
    assert_eq!(functions.len(), 2);
    let mut ids: Vec<_> = claims.iter().map(Claim::id).collect();
    ids.sort();
    assert_eq!(conflict.claims(), ids);
    assert_eq!(conflict.outcome(), &ConflictOutcome::Chosen { claims: ids });
    for (evidence, claim) in functions.iter().zip(&claims) {
        assert_eq!(evidence.fact(), claim.content().fact());
        assert_eq!(evidence.support().claims(), &[claim.id()]);
        let fact = result.fact(&evidence.fact()).unwrap();
        assert_eq!(fact.standings()[&claim.id()], ClaimStanding::Effective);
        let EffectiveValue::FunctionBoundaries {
            body: ScalarValue::Resolved { support },
        } = fact.value()
        else {
            panic!("shared body retained")
        };
        assert_eq!(support, evidence.support());
        assert_eq!(support.value().ranges().len(), 2);
    }
}

#[test]
fn adjacent_ranges_and_holes_do_not_overlap() {
    let claims = [
        function(0x1000, &[(0x1000, 8), (0x3000, 4)]).build(),
        function(0x1008, &[(0x1008, 8), (0x3004, 4)]).build(),
        function(0x2000, &[(0x2000, 8)]).build(),
    ];
    assert_eq!(run(&claims).conflicts(), []);
}

#[test]
fn nested_intervals_and_discontiguous_bridges_form_stable_connected_groups() {
    let claims = [
        function(0x1000, &[(0x1000, 64), (0x3000, 8)]).build(),
        function(0x1010, &[(0x1010, 1)]).build(),
        function(0x1020, &[(0x1020, 1)]).build(),
        function(0x3004, &[(0x3004, 8)]).build(),
        function(0x4000, &[(0x4000, 8)]).build(),
        function(0x4004, &[(0x4004, 8)]).build(),
    ];
    let expected = vec![
        BTreeSet::from([0x1000, 0x1010, 0x1020, 0x3004]),
        BTreeSet::from([0x4000, 0x4004]),
    ];
    let forward = run(&claims);
    assert_eq!(groups(&forward), expected);
    let mut reverse = claims.to_vec();
    reverse.reverse();
    reverse.push(claims[0].clone());
    assert_eq!(forward, run(&reverse));
}

#[test]
fn inapplicable_retracted_and_overruled_bodies_raise_no_cross_entry_constraint() {
    let human = function(0x1000, &[(0x1000, 4)]).build();
    let automatic = Spec::new(
        0x1000,
        FactValue::FunctionBoundaries {
            body: runtime_body(&[(0x1000, 64)]),
        },
        SourceClass::DebugInformation,
    )
    .build();
    let other = function(0x1020, &[(0x1020, 4)]).build();
    let mismatched = function(0x1002, &[(0x1002, 64)]).on(other_input()).build();
    let retracted = function(0x1001, &[(0x1001, 64)]).retracted().build();
    let result = run(&[human, automatic, other, mismatched, retracted]);
    assert_eq!(groups(&result), []);
    assert_eq!(result.conflicts().len(), 1);
    assert_eq!(
        result.conflicts()[0].category(),
        ConflictCategory::DecisionContested
    );
}

#[test]
fn unresolved_body_proposals_do_not_become_effective_overlap_evidence() {
    let first = Spec::new(
        0x1000,
        FactValue::FunctionBoundaries {
            body: runtime_body(&[(0x1000, 4)]),
        },
        SourceClass::BinaryDerivedProof,
    )
    .build();
    let second = Spec::new(
        0x1000,
        FactValue::FunctionBoundaries {
            body: runtime_body(&[(0x1000, 64)]),
        },
        SourceClass::BinaryDerivedProof,
    )
    .build();
    let other = function(0x1020, &[(0x1020, 4)]).build();
    assert_eq!(groups(&run(&[first, second, other])), []);
}

#[test]
fn equal_positions_in_other_inputs_or_image_stages_do_not_overlap() {
    let runtime = function(0x1000, &[(0x1000, 16)]).build();
    let template = runtime.content();
    let file = Claim::new(
        ClaimContent::builder()
            .bounds(&precision_resource_bounds::ResourceBounds::default())
            .element(Element::new(
                current_input(),
                StageAddress::FileImage(FileOffset::new(0x1000)),
            ))
            .value(FactValue::FunctionBoundaries {
                body: FunctionBody::new(vec![
                    StageRange::new(StageAddress::FileImage(FileOffset::new(0x1000)), 16).unwrap(),
                ])
                .unwrap(),
            })
            .source(template.source())
            .producer(template.producer().clone())
            .attribution(template.attribution().clone())
            .evidence(template.evidence())
            .build()
            .unwrap(),
    );
    let other = function(0x1000, &[(0x1000, 16)]).on(other_input()).build();
    let result = resolve(
        &[runtime, file, other],
        &Policy::default(),
        &[current_input(), other_input()],
    );
    assert_eq!(result.conflicts(), []);
}

#[test]
fn retracting_an_overlap_member_removes_only_its_constraint() {
    let first = function(0x1000, &[(0x1000, 16)]).build();
    let second = function(0x1008, &[(0x1008, 16)]).build();
    assert_eq!(run(&[first.clone(), second.clone()]).conflicts().len(), 1);
    let result = run(&[first, second.retracted()]);
    assert_eq!(result.conflicts(), []);
    assert_eq!(result.facts().len(), 2);
}

proptest! {
    #[test]
    fn sweep_components_match_an_independent_byte_membership_graph(
        raw in prop::collection::vec(prop::collection::vec((0u64..48, 1u64..16), 1..5), 0..14)
    ) {
        let bytes: Vec<BTreeSet<u64>> = raw.iter().map(|ranges| ranges.iter().flat_map(|&(start,len)| start..start+len).collect()).collect();
        let claims: Vec<_> = raw.iter().enumerate().map(|(index, ranges)| {
            let entry = 0x1000 + index as u64;
            let mut coverage = vec![(entry, 1)];
            coverage.extend(ranges.iter().map(|&(start,length)| (0x2000+start,length)));
            function(entry, &coverage).build()
        }).collect();
        let mut visited = BTreeSet::new();
        let mut expected = Vec::new();
        for start in 0..bytes.len() {
            if !visited.insert(start) { continue; }
            let mut queue = VecDeque::from([start]);
            let mut group = BTreeSet::new();
            while let Some(index) = queue.pop_front() {
                group.insert(0x1000 + index as u64);
                for neighbor in 0..bytes.len() {
                    if !bytes[index].is_disjoint(&bytes[neighbor]) && visited.insert(neighbor) {
                        queue.push_back(neighbor);
                    }
                }
            }
            if group.len() > 1 { expected.push(group); }
        }
        expected.sort();
        prop_assert_eq!(groups(&run(&claims)), expected);
    }
}
