//! Independent table interpretation and destination arbitration at switch dispatches.
use crate::claim_fixtures::inputs::{current_input, element};
use crate::common::Spec;
use precision_binary_model::{ByteCount, FileOffset, StageAddress, StageRange, VirtualAddress};
use precision_claims::{
    Claim, ClaimContent, ClaimError, ClaimStanding, Combiner, ConflictCategory, ConflictMember,
    EffectiveValue, FactKey, FactKind, FactValue, Membership, Policy, RankEntry, ScalarValue,
    SetAssertion, SetExtent, SetValue, SourceClass, SwitchEntryEncoding, SwitchLayout,
    SwitchLayoutError, resolve,
};
use proptest::prelude::*;
use std::collections::BTreeSet;
fn target(position: u64) -> StageAddress {
    StageAddress::RuntimeImage(VirtualAddress::new(position))
}
fn layout(length: u64, encoding: SwitchEntryEncoding) -> SwitchLayout {
    SwitchLayout::builder()
        .storage(StageRange::new(target(0x2000), length).unwrap())
        .entry_size(ByteCount::new(4))
        .encoding(encoding)
        .build()
        .unwrap()
}
fn table(value: SwitchLayout, source: SourceClass) -> Claim {
    Spec::new(0x1000, FactValue::SwitchLayout { layout: value }, source).build()
}
fn destinations(members: &[u64], extent: SetExtent, source: SourceClass) -> Claim {
    Spec::new(
        0x1000,
        FactValue::SwitchTargets {
            targets: SetAssertion::builder()
                .members(members.iter().copied().map(target).collect())
                .extent(extent)
                .build(),
        },
        source,
    )
    .build()
}
fn targets(resolution: &precision_claims::Resolution) -> &SetValue<StageAddress> {
    let EffectiveValue::SwitchTargets { targets } = resolution
        .fact(
            &FactKey::builder()
                .element(element(0x1000))
                .kind(FactKind::SwitchTargets)
                .build(),
        )
        .unwrap()
        .value()
    else {
        panic!("switch targets");
    };
    targets
}
fn included(resolution: &precision_claims::Resolution) -> BTreeSet<u64> {
    targets(resolution)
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
fn run(claims: &[Claim]) -> precision_claims::Resolution {
    resolve(claims, &Policy::default(), &[current_input()])
}
#[test]
fn competing_layouts_leave_independently_supported_destinations_effective() {
    let absolute = layout(8, SwitchEntryEncoding::Absolute {});
    let relative = layout(
        8,
        SwitchEntryEncoding::Relative {
            base: target(0x3000),
        },
    );
    let claims = [
        table(absolute, SourceClass::BinaryDerivedProof),
        table(relative, SourceClass::BinaryDerivedProof),
        destinations(&[7, 9], SetExtent::Open, SourceClass::DynamicObservation),
    ];
    let resolution = run(&claims);
    let EffectiveValue::SwitchLayout {
        layout: ScalarValue::Unresolved { candidates },
    } = resolution
        .fact(&claims[0].content().fact())
        .unwrap()
        .value()
    else {
        panic!("layout tie");
    };
    assert_eq!(candidates.len(), 2);
    assert_eq!(included(&resolution), BTreeSet::from([7, 9]));
    assert_eq!(resolution.conflicts().len(), 1);
    assert_eq!(resolution.conflicts()[0].member(), None);
    assert_eq!(
        resolution
            .fact(&claims[2].content().fact())
            .unwrap()
            .standings()[&claims[2].id()],
        ClaimStanding::Effective
    );
}
#[test]
fn a_human_layout_pin_survives_automatic_claims_and_retraction_restores_them() {
    let automatic = table(
        layout(8, SwitchEntryEncoding::Absolute {}),
        SourceClass::BinaryDerivedProof,
    );
    let pinned = table(
        layout(16, SwitchEntryEncoding::Absolute {}),
        SourceClass::HumanDecision,
    );
    let resolution = run(&[automatic.clone(), pinned.clone()]);
    let EffectiveValue::SwitchLayout {
        layout: ScalarValue::Resolved { support },
    } = resolution
        .fact(&automatic.content().fact())
        .unwrap()
        .value()
    else {
        panic!("pinned layout");
    };
    assert_eq!(support.claims(), &[pinned.id()]);
    assert_eq!(support.value().entry_count(), 4);
    assert_eq!(
        resolution.conflicts()[0].category(),
        ConflictCategory::DecisionContested
    );
    let restored = run(&[automatic.clone(), pinned.retracted()]);
    let EffectiveValue::SwitchLayout {
        layout: ScalarValue::Resolved { support },
    } = restored.fact(&automatic.content().fact()).unwrap().value()
    else {
        panic!("restored layout");
    };
    assert_eq!(support.claims(), &[automatic.id()]);
    assert_eq!(restored.conflicts(), []);
}
#[test]
fn observed_targets_refute_automatic_exclusions_but_never_human_closed_sets() {
    for source in [
        SourceClass::DynamicObservation,
        SourceClass::BinaryDerivedProof,
    ] {
        let closed = destinations(&[7], SetExtent::Closed, SourceClass::BinaryDerivedProof);
        let observed = destinations(&[9], SetExtent::Open, source);
        let resolution = run(&[closed, observed.clone()]);
        assert_eq!(included(&resolution), BTreeSet::from([7, 9]));
        assert_eq!(targets(&resolution).closed_by(), []);
        assert_eq!(
            resolution.conflicts()[0].category(),
            ConflictCategory::Refutation
        );
        assert_eq!(
            resolution.conflicts()[0].member(),
            Some(ConflictMember::SwitchTarget { target: target(9) })
        );
        let human = destinations(&[7], SetExtent::Closed, SourceClass::HumanDecision);
        let resolution = run(&[human.clone(), observed]);
        assert_eq!(included(&resolution), BTreeSet::from([7]));
        assert_eq!(targets(&resolution).closed_by(), &[human.id()]);
        assert_eq!(
            resolution.conflicts()[0].category(),
            ConflictCategory::DecisionContested
        );
    }
}
#[test]
fn dynamic_evidence_never_certifies_switch_destination_completeness() {
    let closed = destinations(&[7], SetExtent::Closed, SourceClass::DynamicObservation);
    let resolution = run(std::slice::from_ref(&closed));
    assert_eq!(targets(&resolution).entries(), []);
    assert_eq!(targets(&resolution).closed_by(), []);
    assert_eq!(
        resolution
            .fact(&closed.content().fact())
            .unwrap()
            .standings()[&closed.id()],
        ClaimStanding::Unranked
    );
}
#[test]
fn layout_and_target_ids_preserve_every_semantic_field_and_canonical_storage() {
    let original = layout(8, SwitchEntryEncoding::Absolute {});
    let alternatives = [
        original,
        layout(12, SwitchEntryEncoding::Absolute {}),
        layout(
            8,
            SwitchEntryEncoding::Relative {
                base: target(0x3000),
            },
        ),
        layout(
            8,
            SwitchEntryEncoding::Relative {
                base: target(0x4000),
            },
        ),
        SwitchLayout::builder()
            .storage(original.storage())
            .entry_size(ByteCount::new(2))
            .encoding(original.encoding())
            .build()
            .unwrap(),
        SwitchLayout::builder()
            .storage(StageRange::new(target(0x3000), 8).unwrap())
            .entry_size(original.entry_size())
            .encoding(original.encoding())
            .build()
            .unwrap(),
    ];
    let claims = alternatives.map(|value| table(value, SourceClass::BinaryDerivedProof));
    assert_eq!(
        claims.iter().map(Claim::id).collect::<BTreeSet<_>>().len(),
        alternatives.len()
    );
    for claim in claims {
        assert_eq!(
            serde_json::from_str::<Claim>(&serde_json::to_string(&claim).unwrap()).unwrap(),
            claim
        );
    }
    let open = destinations(&[9, 7, 9], SetExtent::Open, SourceClass::BinaryDerivedProof);
    assert_eq!(
        open.id(),
        destinations(&[7, 9], SetExtent::Open, SourceClass::BinaryDerivedProof).id()
    );
    assert_ne!(
        open.id(),
        destinations(&[7, 9], SetExtent::Closed, SourceClass::BinaryDerivedProof).id()
    );
}
#[test]
fn claims_reject_table_or_destination_stages_inconsistent_with_the_dispatch() {
    let valid = table(
        layout(8, SwitchEntryEncoding::Absolute {}),
        SourceClass::HumanDecision,
    );
    let content = valid.content();
    let foreign = StageAddress::FileImage(FileOffset::new(0x2000));
    let wrong = SwitchLayout::builder()
        .storage(StageRange::new(foreign, 8).unwrap())
        .entry_size(ByteCount::new(4))
        .encoding(SwitchEntryEncoding::Absolute {})
        .build()
        .unwrap();
    let build = |value| {
        ClaimContent::builder()
            .bounds(&precision_resource_bounds::ResourceBounds::default())
            .element(content.element())
            .value(value)
            .source(content.source())
            .producer(content.producer().clone())
            .attribution(content.attribution().clone())
            .evidence(content.evidence())
            .build()
    };
    let refused = build(FactValue::SwitchLayout { layout: wrong }).unwrap_err();
    let expected = SwitchLayoutError::DispatchStageMismatch {
        dispatch: content.element().address().unwrap(),
        storage: wrong.storage(),
    };
    assert_eq!(refused, ClaimError::SwitchLayout(expected));
    let source = std::error::Error::source(&refused).unwrap();
    assert_eq!(source.downcast_ref::<SwitchLayoutError>(), Some(&expected));
    assert_eq!(refused.to_string(), expected.to_string());
    let target_value = FactValue::SwitchTargets {
        targets: SetAssertion::builder()
            .members(BTreeSet::from([foreign]))
            .extent(SetExtent::Open)
            .build(),
    };
    assert_eq!(
        build(target_value).unwrap_err(),
        ClaimError::SwitchTargetStageMismatch {
            element: content.element().address().unwrap(),
            target: foreign
        }
    );
    let mut encoded = serde_json::to_value(content).unwrap();
    encoded["value"]["layout"] = serde_json::to_value(wrong).unwrap();
    assert!(serde_json::from_value::<ClaimContent>(encoded).is_err());
}
#[test]
fn both_switch_policies_follow_the_decided_source_row() {
    let base = Policy::default();
    let expected = [
        RankEntry::any(SourceClass::HumanDecision),
        RankEntry::any(SourceClass::BinaryDerivedProof),
        RankEntry::any(SourceClass::DynamicObservation),
        RankEntry::only()
            .source(SourceClass::DebugInformation)
            .evidence(precision_claims::EvidenceClass::Exact)
            .build(),
        RankEntry::any(SourceClass::AnalysisHeuristic),
        RankEntry::any(SourceClass::LlmDecision),
        RankEntry::any(SourceClass::LlmSuggestion),
    ];
    for (kind, combiner) in [
        (FactKind::SwitchLayout, Combiner::PickOne),
        (FactKind::SwitchTargets, Combiner::ProvenanceUnion),
    ] {
        assert_eq!(base.base(kind).ranking(), expected);
        assert_eq!(base.base(kind).combiner(), combiner);
    }
}
proptest! {
    #[test]
    fn equal_closed_switch_destinations_keep_exactly_the_intersection(
        left in prop::collection::btree_set(0_u64..24, 0..12), right in prop::collection::btree_set(0_u64..24, 0..12)) {
        let expected: BTreeSet<_> = left.intersection(&right).copied().collect();
        let unresolved: BTreeSet<_> = left.symmetric_difference(&right).copied().collect();
        let claims = [destinations(&left.into_iter().collect::<Vec<_>>(), SetExtent::Closed, SourceClass::BinaryDerivedProof), destinations(&right.into_iter().collect::<Vec<_>>(), SetExtent::Closed, SourceClass::BinaryDerivedProof)];
        let resolution = run(&claims);
        prop_assert_eq!(included(&resolution), expected);
        let disputed: BTreeSet<_> = resolution.conflicts().iter().map(|conflict| {
            let Some(ConflictMember::SwitchTarget { target }) = conflict.member() else { panic!("switch member"); }; target.get()
        }).collect();
        prop_assert_eq!(disputed, unresolved);
        prop_assert_eq!(run(&[claims[1].clone(), claims[0].clone(), claims[0].clone()]), resolution);
    }
}
