//! Explicit reference membership, human removals and retained provenance.
use crate::claim_fixtures::inputs::{current_input, element};
use crate::common::Spec;
use precision_binary_model::{FileOffset, StageAddress, VirtualAddress};
use precision_claims::{
    Claim, ClaimContent, ClaimError, ClaimStanding, Combiner, ConflictCategory, ConflictMember,
    ConflictOutcome, CrossReference, CrossReferenceKind, EffectiveValue, EvidenceClass, FactKey,
    FactKind, FactValue, KindPolicy, Membership, Policy, RankEntry, ReferenceAssertion, Resolution,
    ScalarValue, SetValue, SourceClass, resolve,
};
use proptest::prelude::*;
use std::collections::BTreeSet;

fn edge(position: u64, kind: CrossReferenceKind) -> CrossReference {
    CrossReference::builder()
        .target(StageAddress::RuntimeImage(VirtualAddress::new(position)))
        .kind(kind)
        .build()
}
fn assertion(reference: CrossReference, membership: Membership, source: SourceClass) -> Spec {
    Spec::new(
        0x1000,
        FactValue::CrossReferences {
            assertion: ReferenceAssertion::builder()
                .reference(reference)
                .membership(membership)
                .build(),
        },
        source,
    )
}
fn run(claims: &[Claim]) -> Resolution {
    resolve(claims, &Policy::default(), &[current_input()])
}
fn value(resolution: &Resolution) -> &SetValue<CrossReference> {
    let EffectiveValue::CrossReferences { references } = resolution
        .fact(
            &FactKey::builder()
                .element(element(0x1000))
                .kind(FactKind::CrossReferences)
                .build(),
        )
        .unwrap()
        .value()
    else {
        panic!("reference slot");
    };
    references
}
fn included(resolution: &Resolution) -> BTreeSet<CrossReference> {
    value(resolution)
        .entries()
        .iter()
        .filter_map(|entry| match entry.membership() {
            ScalarValue::Resolved { support } if *support.value() == Membership::Included => {
                Some(*entry.member())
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
fn references_union_across_sources_and_keep_every_support_for_shared_edges() {
    let sources = [
        SourceClass::BinaryDerivedProof,
        SourceClass::DynamicObservation,
        SourceClass::DebugInformation,
        SourceClass::ForeignImport,
    ];
    let mut claims = Vec::new();
    for (index, source) in sources.into_iter().enumerate() {
        claims.push(
            assertion(
                edge(7, CrossReferenceKind::Call),
                Membership::Included,
                source,
            )
            .build(),
        );
        claims.push(
            assertion(
                edge(9 + index as u64, CrossReferenceKind::Data),
                Membership::Included,
                source,
            )
            .build(),
        );
    }
    let resolution = run(&claims);
    assert_eq!(included(&resolution).len(), 5);
    assert_eq!(value(&resolution).closed_by(), []);
    assert_eq!(resolution.conflicts(), []);
    for claim in &claims {
        assert_eq!(standing(&resolution, claim), ClaimStanding::Effective);
    }
    let shared = value(&resolution)
        .entries()
        .iter()
        .find(|entry| *entry.member() == edge(7, CrossReferenceKind::Call))
        .unwrap();
    let ScalarValue::Resolved { support } = shared.membership() else {
        panic!("shared edge");
    };
    let mut ids: Vec<_> = claims.iter().step_by(2).map(Claim::id).collect();
    ids.sort();
    assert_eq!(support.claims(), ids);
}

#[test]
fn a_human_removal_affects_only_that_typed_edge_and_retraction_restores_it() {
    let edges = CrossReferenceKind::ALL.map(|kind| edge(7, kind));
    let mut claims: Vec<_> = edges
        .iter()
        .map(|&reference| {
            assertion(
                reference,
                Membership::Included,
                SourceClass::BinaryDerivedProof,
            )
            .build()
        })
        .collect();
    let removed = assertion(edges[0], Membership::Excluded, SourceClass::HumanDecision).build();
    claims.push(removed.clone());
    let resolution = run(&claims);
    assert_eq!(included(&resolution), BTreeSet::from([edges[1], edges[2]]));
    assert_eq!(standing(&resolution, &removed), ClaimStanding::Effective);
    assert_eq!(standing(&resolution, &claims[0]), ClaimStanding::Overruled);
    let [conflict] = resolution.conflicts() else {
        panic!("removed edge");
    };
    assert_eq!(
        conflict.member(),
        Some(ConflictMember::CrossReference {
            reference: edges[0]
        })
    );
    assert_eq!(conflict.category(), ConflictCategory::DecisionContested);
    assert!(
        matches!(conflict.outcome(), ConflictOutcome::Chosen { claims } if claims == &[removed.id()])
    );
    let future = edge(99, CrossReferenceKind::Call);
    claims.push(
        assertion(
            future,
            Membership::Included,
            SourceClass::DynamicObservation,
        )
        .build(),
    );
    assert!(included(&run(&claims)).contains(&future));
    claims[3] = removed.retracted();
    assert_eq!(
        included(&run(&claims)),
        BTreeSet::from([edges[0], edges[1], edges[2], future])
    );
    assert_eq!(run(&claims).conflicts(), []);
}

#[test]
fn human_additions_and_removals_tie_without_discarding_unrelated_references() {
    let reference = edge(7, CrossReferenceKind::Data);
    let yes = assertion(reference, Membership::Included, SourceClass::HumanDecision).build();
    let no = assertion(reference, Membership::Excluded, SourceClass::HumanDecision).build();
    let other = edge(9, CrossReferenceKind::Jump);
    let derived = assertion(other, Membership::Included, SourceClass::BinaryDerivedProof).build();
    let resolution = run(&[yes.clone(), no.clone(), derived]);
    assert_eq!(included(&resolution), BTreeSet::from([other]));
    assert_eq!(standing(&resolution, &yes), ClaimStanding::Tied);
    assert_eq!(standing(&resolution, &no), ClaimStanding::Tied);
    let entry = value(&resolution)
        .entries()
        .iter()
        .find(|entry| *entry.member() == reference)
        .unwrap();
    let ScalarValue::Unresolved { candidates } = entry.membership() else {
        panic!("human tie");
    };
    assert_eq!(candidates.len(), 2);
    assert!(matches!(
        resolution.conflicts()[0].outcome(),
        ConflictOutcome::Unresolved
    ));
    assert_eq!(
        resolution.conflicts()[0].member(),
        Some(ConflictMember::CrossReference { reference })
    );
}

#[test]
fn no_automatic_source_can_remove_an_edge_even_under_custom_rankings() {
    let base = Policy::default();
    let policy = Policy::builder()
        .names(base.base(FactKind::Name).clone())
        .comments(base.base(FactKind::Comment).clone())
        .cross_references(
            KindPolicy::builder()
                .combiner(Combiner::ProvenanceUnion)
                .ranking(SourceClass::ALL.map(RankEntry::any).to_vec())
                .build(),
        )
        .build()
        .unwrap();
    let reference = edge(7, CrossReferenceKind::Call);
    for source in SourceClass::ALL
        .into_iter()
        .filter(|&s| s != SourceClass::HumanDecision)
    {
        let yes = assertion(
            reference,
            Membership::Included,
            SourceClass::BinaryDerivedProof,
        )
        .build();
        let no = assertion(reference, Membership::Excluded, source).build();
        let resolution = resolve(&[yes, no.clone()], &policy, &[current_input()]);
        assert_eq!(included(&resolution), BTreeSet::from([reference]));
        assert_eq!(standing(&resolution, &no), ClaimStanding::Unranked);
        assert_eq!(resolution.conflicts(), []);
        let retracted = no.retracted();
        assert_eq!(
            standing(
                &resolve(
                    std::slice::from_ref(&retracted),
                    &policy,
                    &[current_input()]
                ),
                &retracted
            ),
            ClaimStanding::Retracted
        );
    }
}

#[test]
fn reference_policy_admits_exact_debug_but_requires_explicit_opt_in_for_other_classes() {
    let policy = Policy::default();
    let row = policy.base(FactKind::CrossReferences);
    assert_eq!(row.combiner(), Combiner::ProvenanceUnion);
    let sources = [
        SourceClass::HumanDecision,
        SourceClass::BinaryDerivedProof,
        SourceClass::DynamicObservation,
        SourceClass::DebugInformation,
        SourceClass::ForeignImport,
    ];
    for (rank, source) in sources.into_iter().enumerate() {
        assert_eq!(
            row.ranking()
                .iter()
                .position(|entry| entry.covers(source, EvidenceClass::Exact)),
            Some(rank)
        );
    }
    for source in [
        SourceClass::ImportedSource,
        SourceClass::TypeLibrary,
        SourceClass::LibrarySignature,
        SourceClass::LlmDecision,
        SourceClass::AnalysisHeuristic,
        SourceClass::LlmSuggestion,
    ] {
        assert_eq!(
            row.ranking()
                .iter()
                .position(|entry| entry.covers(source, EvidenceClass::Exact)),
            None
        );
    }
    for evidence in [EvidenceClass::Reanchored, EvidenceClass::Unanchored] {
        assert_eq!(
            row.ranking()
                .iter()
                .position(|entry| entry.covers(SourceClass::DebugInformation, evidence)),
            None
        );
    }
}

#[test]
fn canonical_claims_distinguish_relation_membership_and_stage_and_reject_cross_stage_targets() {
    let reference = edge(7, CrossReferenceKind::Call);
    let valid = assertion(reference, Membership::Included, SourceClass::HumanDecision).build();
    let ids: BTreeSet<_> = CrossReferenceKind::ALL
        .into_iter()
        .flat_map(|kind| {
            [Membership::Included, Membership::Excluded].map(move |membership| {
                assertion(edge(7, kind), membership, SourceClass::HumanDecision)
                    .build()
                    .id()
            })
        })
        .collect();
    assert_eq!(ids.len(), 6);
    let json = serde_json::to_string(&valid).unwrap();
    assert_eq!(serde_json::from_str::<Claim>(&json).unwrap(), valid);
    let content = valid.content();
    let foreign = StageAddress::FileImage(FileOffset::new(7));
    let wrong = FactValue::CrossReferences {
        assertion: ReferenceAssertion::builder()
            .reference(
                CrossReference::builder()
                    .target(foreign)
                    .kind(reference.kind())
                    .build(),
            )
            .membership(Membership::Included)
            .build(),
    };
    let rejected = ClaimContent::builder()
        .bounds(&precision_resource_bounds::ResourceBounds::default())
        .element(content.element())
        .value(wrong)
        .source(content.source())
        .producer(content.producer().clone())
        .attribution(content.attribution().clone())
        .evidence(content.evidence())
        .build();
    assert_eq!(
        rejected.unwrap_err(),
        ClaimError::ReferenceStageMismatch {
            element: content.element().address().unwrap(),
            target: foreign
        }
    );
    let mut encoded = serde_json::to_value(content).unwrap();
    encoded["value"]["assertion"]["reference"]["target"] = serde_json::to_value(foreign).unwrap();
    assert!(serde_json::from_value::<ClaimContent>(encoded).is_err());
    let mut tampered = serde_json::to_value(&valid).unwrap();
    tampered["content"]["value"]["assertion"]["membership"] = "excluded".into();
    assert!(serde_json::from_value::<Claim>(tampered).is_err());
}

proptest! {
    #[test]
    fn explicit_human_removals_match_an_independent_set_difference_and_ignore_arrival_order(
        additions in prop::collection::btree_set((0_u64..32, 0_usize..3), 1..24),
        removals in prop::collection::btree_set((0_u64..32, 0_usize..3), 0..24),
    ) {
        let convert = |&(address, kind): &(u64, usize)| edge(address, CrossReferenceKind::ALL[kind]);
        let expected: BTreeSet<_> = additions.difference(&removals).map(convert).collect();
        let mut claims: Vec<_> = additions.iter().map(|pair| assertion(convert(pair), Membership::Included, SourceClass::BinaryDerivedProof).build()).collect();
        claims.extend(removals.iter().map(|pair| assertion(convert(pair), Membership::Excluded, SourceClass::HumanDecision).build()));
        let resolution = run(&claims);
        prop_assert_eq!(included(&resolution), expected);
        prop_assert_eq!(value(&resolution).closed_by(), []);
        let mut reversed = claims.clone(); reversed.reverse(); reversed.extend(claims);
        prop_assert_eq!(run(&reversed), resolution);
    }
}
