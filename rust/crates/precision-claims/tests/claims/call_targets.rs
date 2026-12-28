//! Set-valued call-target arbitration from the decided provenance and closed-set requirements.
use crate::claim_fixtures::inputs::{current_input, element};
use crate::common::Spec;
use precision_binary_model::{StageAddress, VirtualAddress};
use precision_claims::{
    Claim, ClaimStanding, ConflictCategory, ConflictMember, EffectiveValue, FactKey, FactKind,
    FactValue, Membership, Policy, Resolution, ScalarValue, SetAssertion, SetExtent, SetValue,
    SourceClass, resolve,
};
use proptest::prelude::*;
use std::collections::BTreeSet;

fn target(position: u64) -> StageAddress {
    StageAddress::RuntimeImage(VirtualAddress::new(position))
}
fn assertion(members: &[u64], extent: SetExtent, source: SourceClass) -> Spec {
    Spec::new(
        0x1000,
        FactValue::CallTargets {
            targets: SetAssertion::builder()
                .members(members.iter().copied().map(target).collect())
                .extent(extent)
                .build(),
        },
        source,
    )
}
fn run(claims: &[Claim]) -> Resolution {
    resolve(claims, &Policy::default(), &[current_input()])
}
fn value(resolution: &Resolution) -> &SetValue<StageAddress> {
    let EffectiveValue::CallTargets { targets } = resolution
        .fact(
            &FactKey::builder()
                .element(element(0x1000))
                .kind(FactKind::CallTargets)
                .build(),
        )
        .unwrap()
        .value()
    else {
        panic!("target slot");
    };
    targets
}
fn included(resolution: &Resolution) -> Vec<u64> {
    value(resolution)
        .entries()
        .iter()
        .filter_map(|entry| match entry.membership() {
            ScalarValue::Resolved { support } if *support.value() == Membership::Included => {
                Some(entry.member().get())
            }
            _ => None,
        })
        .collect()
}
fn standing(resolution: &Resolution, claim: &Claim) -> ClaimStanding {
    resolution
        .fact(&claim.content().fact())
        .unwrap()
        .standings()[&claim.id()]
}

#[test]
fn open_claims_union_across_ranks_and_retain_all_support_for_each_member() {
    let proof = assertion(&[7, 9], SetExtent::Open, SourceClass::BinaryDerivedProof).build();
    let heuristic = assertion(&[9, 11], SetExtent::Open, SourceClass::AnalysisHeuristic).build();
    let resolution = run(&[proof.clone(), heuristic.clone()]);
    assert_eq!(included(&resolution), [7, 9, 11]);
    assert_eq!(value(&resolution).closed_by(), []);
    assert_eq!(resolution.conflicts(), []);
    assert_eq!(standing(&resolution, &proof), ClaimStanding::Effective);
    assert_eq!(standing(&resolution, &heuristic), ClaimStanding::Effective);
    let ScalarValue::Resolved { support } = value(&resolution).entries()[1].membership() else {
        panic!("shared member");
    };
    let mut ids = vec![proof.id(), heuristic.id()];
    ids.sort();
    assert_eq!(support.claims(), ids);
}

#[test]
fn a_stronger_closed_set_excludes_lower_guesses_and_retains_partial_support() {
    let closed = assertion(&[7], SetExtent::Closed, SourceClass::BinaryDerivedProof).build();
    let guesses = assertion(&[7, 9], SetExtent::Open, SourceClass::AnalysisHeuristic).build();
    let resolution = run(&[closed.clone(), guesses.clone()]);
    assert_eq!(included(&resolution), [7]);
    assert_eq!(value(&resolution).closed_by(), &[closed.id()]);
    assert_eq!(
        standing(&resolution, &guesses),
        ClaimStanding::PartiallyEffective
    );
    let [conflict] = resolution.conflicts() else {
        panic!("excluded guess");
    };
    assert_eq!(
        conflict.member(),
        Some(ConflictMember::CallTarget { target: target(9) })
    );
    assert_eq!(conflict.category(), ConflictCategory::EvidenceDisagreement);
}

#[test]
fn equal_closed_sets_keep_their_common_part_and_distinct_unresolved_member_conflicts() {
    let left = assertion(&[7, 9], SetExtent::Closed, SourceClass::BinaryDerivedProof).build();
    let right = assertion(&[7, 11], SetExtent::Closed, SourceClass::BinaryDerivedProof).build();
    let resolution = run(&[left.clone(), right.clone()]);
    assert_eq!(included(&resolution), [7]);
    assert_eq!(value(&resolution).closed_by(), []);
    assert_eq!(
        standing(&resolution, &left),
        ClaimStanding::PartiallyEffective
    );
    assert_eq!(
        standing(&resolution, &right),
        ClaimStanding::PartiallyEffective
    );
    assert_eq!(resolution.conflicts().len(), 2);
    let members: BTreeSet<_> = resolution
        .conflicts()
        .iter()
        .map(|conflict| conflict.member().unwrap().address().get())
        .collect();
    assert_eq!(members, BTreeSet::from([9, 11]));
    assert_ne!(
        resolution.conflicts()[0].id(),
        resolution.conflicts()[1].id()
    );
    for entry in &value(&resolution).entries()[1..] {
        let ScalarValue::Unresolved { candidates } = entry.membership() else {
            panic!("membership tie");
        };
        assert_eq!(candidates.len(), 2);
    }
}

#[test]
fn observed_and_proven_members_refute_automatic_closed_exclusions() {
    for source in [
        SourceClass::DynamicObservation,
        SourceClass::BinaryDerivedProof,
    ] {
        let closed = assertion(&[7], SetExtent::Closed, SourceClass::DebugInformation).build();
        let observed = assertion(&[9], SetExtent::Open, source).build();
        let resolution = run(&[closed.clone(), observed.clone()]);
        assert_eq!(included(&resolution), [7, 9]);
        assert_eq!(value(&resolution).closed_by(), []);
        assert_eq!(
            standing(&resolution, &closed),
            ClaimStanding::PartiallyEffective
        );
        assert_eq!(standing(&resolution, &observed), ClaimStanding::Effective);
        assert_eq!(
            resolution.conflicts()[0].category(),
            ConflictCategory::Refutation
        );
        let restored = run(&[closed.clone(), observed.retracted()]);
        assert_eq!(included(&restored), [7]);
        assert_eq!(value(&restored).closed_by(), &[closed.id()]);
        assert_eq!(restored.conflicts(), []);
    }
}

#[test]
fn human_closed_sets_remain_pinned_and_human_ties_keep_common_targets() {
    let human = assertion(&[7], SetExtent::Closed, SourceClass::HumanDecision).build();
    let observed = assertion(&[9], SetExtent::Open, SourceClass::DynamicObservation).build();
    let resolution = run(&[human.clone(), observed.clone()]);
    assert_eq!(included(&resolution), [7]);
    assert_eq!(value(&resolution).closed_by(), &[human.id()]);
    assert_eq!(standing(&resolution, &observed), ClaimStanding::Overruled);
    assert_eq!(
        resolution.conflicts()[0].category(),
        ConflictCategory::DecisionContested
    );
    let other = assertion(&[7, 9], SetExtent::Closed, SourceClass::HumanDecision).build();
    let tie = run(&[human, other, observed]);
    assert_eq!(included(&tie), [7]);
    assert_eq!(value(&tie).closed_by(), []);
    assert_eq!(
        tie.conflicts()[0].category(),
        ConflictCategory::HumanDecisionsDisagree
    );
}

#[test]
fn observations_cannot_certify_completeness_and_empty_closed_sets_are_meaningful() {
    let observed = assertion(&[], SetExtent::Closed, SourceClass::DynamicObservation).build();
    let resolution = run(std::slice::from_ref(&observed));
    assert_eq!(standing(&resolution, &observed), ClaimStanding::Unranked);
    assert_eq!(value(&resolution).closed_by(), []);
    let empty = assertion(&[], SetExtent::Closed, SourceClass::BinaryDerivedProof).build();
    let guess = assertion(&[9], SetExtent::Open, SourceClass::LlmSuggestion).build();
    let resolution = run(&[empty.clone(), guess.clone()]);
    assert_eq!(included(&resolution), Vec::<u64>::new());
    assert_eq!(value(&resolution).closed_by(), &[empty.id()]);
    assert_eq!(standing(&resolution, &guess), ClaimStanding::Overruled);
}

#[test]
fn canonical_member_order_and_extent_are_part_of_claim_identity() {
    let ordered = assertion(&[7, 9], SetExtent::Open, SourceClass::AnalysisHeuristic).build();
    let repeated = assertion(&[9, 7, 9], SetExtent::Open, SourceClass::AnalysisHeuristic).build();
    let closed = assertion(&[7, 9], SetExtent::Closed, SourceClass::AnalysisHeuristic).build();
    assert_eq!(ordered, repeated);
    assert_ne!(closed.id(), ordered.id());
    assert_eq!(
        serde_json::from_str::<Claim>(&serde_json::to_string(&closed).unwrap()).unwrap(),
        closed
    );
}

proptest! {
    #[test]
    fn equal_closed_assertions_resolve_exactly_the_intersection_and_leave_the_difference_unresolved(
        left in prop::collection::btree_set(1_u64..32,0..20), right in prop::collection::btree_set(1_u64..32,0..20)
    ) {
        let claims = [
            assertion(&left.iter().copied().collect::<Vec<_>>(), SetExtent::Closed, SourceClass::BinaryDerivedProof).by("left").build(),
            assertion(&right.iter().copied().collect::<Vec<_>>(), SetExtent::Closed, SourceClass::BinaryDerivedProof).by("right").build(),
        ];
        let resolution = run(&claims);
        let common: Vec<_> = left.intersection(&right).copied().collect();
        prop_assert_eq!(included(&resolution), common);
        let disputed: BTreeSet<_> = value(&resolution).entries().iter().filter_map(|entry|
            matches!(entry.membership(), ScalarValue::Unresolved { .. }).then_some(entry.member().get())).collect();
        prop_assert_eq!(disputed, left.symmetric_difference(&right).copied().collect());
        let reversed = run(&[claims[1].clone(), claims[0].clone(), claims[1].clone()]);
        prop_assert_eq!(resolution, reversed);
    }
}

#[test]
fn mixed_image_stages_are_rejected_at_construction_and_deserialization() {
    use precision_binary_model::FileOffset;
    use precision_claims::{ClaimContent, ClaimError};
    let template = assertion(&[7], SetExtent::Open, SourceClass::BinaryDerivedProof).build();
    let content = template.content();
    let foreign = StageAddress::FileImage(FileOffset::new(7));
    let invalid = ClaimContent::builder()
        .bounds(&precision_resource_bounds::ResourceBounds::default())
        .element(content.element())
        .value(FactValue::CallTargets {
            targets: SetAssertion::builder()
                .members(BTreeSet::from([foreign]))
                .extent(SetExtent::Closed)
                .build(),
        })
        .source(content.source())
        .producer(content.producer().clone())
        .attribution(content.attribution().clone())
        .evidence(content.evidence())
        .build();
    assert_eq!(
        invalid.unwrap_err(),
        ClaimError::TargetStageMismatch {
            element: content.element().address().unwrap(),
            target: foreign
        }
    );
    let mut encoded = serde_json::to_value(content).unwrap();
    encoded["value"]["targets"]["members"][0] = serde_json::to_value(foreign).unwrap();
    assert!(serde_json::from_value::<ClaimContent>(encoded).is_err());
}
