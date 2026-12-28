//! Effective read changes and deterministic transitive analysis recomputation.
use crate::claim_fixtures::inputs::current_input;
use crate::common::{Spec, name_slot, primary};
use crate::fact_fixtures::assertions;
use precision_binary_model::{ImageStage, StageAddress, VirtualAddress};
use precision_claims::*;
use proptest::prelude::*;
use std::collections::BTreeSet;

#[test]
fn every_effective_family_and_support_change_is_detected_in_both_stages() {
    for stage in [ImageStage::FileImage, ImageStage::RuntimeImage] {
        for (first, second) in assertions(stage) {
            let before_claim = Spec::new(0x1000, first.clone(), SourceClass::HumanDecision)
                .in_stage(stage)
                .build();
            let second_claim = Spec::new(0x1000, second, SourceClass::HumanDecision)
                .in_stage(stage)
                .build();
            let equal_claim = Spec::new(0x1000, first, SourceClass::HumanDecision)
                .in_stage(stage)
                .by("another-author")
                .build();
            let policy = Policy::default();
            let before = resolve(
                std::slice::from_ref(&before_claim),
                &policy,
                &[current_input()],
            );
            let slot = before_claim.content().fact();
            for additional in [second_claim, equal_claim] {
                let after = resolve(
                    &[before_claim.clone(), additional],
                    &policy,
                    &[current_input()],
                );
                assert_eq!(after.changed_values(&before), [slot]);
                assert_eq!(before.changed_values(&after), [slot]);
                assert_eq!(after.changed_values(&after), []);
            }
        }
    }
}

#[test]
fn source_control_changes_are_reads_but_losing_standings_are_not() {
    let value = FactValue::NoReturn {
        behavior: ReturnBehavior::Returns,
    };
    let pinned = Spec::new(0x1000, value, SourceClass::HumanDecision).build();
    let loser = Spec::new(
        0x1000,
        FactValue::NoReturn {
            behavior: ReturnBehavior::DoesNotReturn,
        },
        SourceClass::AnalysisHeuristic,
    )
    .build();
    let claims = [pinned.clone(), loser.clone()];
    let policy = Policy::default();
    let before = resolve(&claims, &policy, &[current_input()]);
    let retired = resolve(
        &[pinned.clone(), loser.retracted()],
        &policy,
        &[current_input()],
    );
    assert_eq!(retired.changed_values(&before), []);
    let disabled = policy.with_source_override(
        SourceActivationOverride::builder()
            .selector(
                SourceSelector::builder()
                    .source(SourceClass::HumanDecision)
                    .build(),
            )
            .activation(SourceActivation::Disabled)
            .decided_by(pinned.content().attribution().clone())
            .build(),
    );
    let after = resolve(&claims, &disabled, &[current_input()]);
    assert_eq!(after.changed_values(&before), [pinned.content().fact()]);
}

#[test]
fn every_non_reproducible_source_is_retained_and_retracted_duplicates_dominate() {
    let claims: Vec<_> = SourceClass::ALL
        .into_iter()
        .map(|source| {
            Spec::new(0x1000, primary(source.name()), source)
                .dependencies(vec![name_slot(0x2000)])
                .build()
        })
        .collect();
    let expected: BTreeSet<_> = claims
        .iter()
        .filter(|claim| {
            matches!(
                claim.content().source(),
                SourceClass::BinaryDerivedProof | SourceClass::AnalysisHeuristic
            )
        })
        .map(Claim::id)
        .collect();
    let index = DependencyIndex::new(&claims);
    assert_eq!(
        index.invalidated(&[name_slot(0x2000)]),
        expected.into_iter().collect::<Vec<_>>()
    );
    let retracted: Vec<_> = claims.iter().cloned().map(Claim::retracted).collect();
    let retired_index = DependencyIndex::new(claims.iter().chain(&retracted));
    assert_eq!(retired_index.invalidated(&[name_slot(0x2000)]), []);
    assert_eq!(
        retired_index,
        DependencyIndex::new(retracted.iter().chain(&claims))
    );
}

#[test]
fn dependencies_preserve_complete_subject_stage_and_component_identity() {
    let runtime = name_slot(0x1000);
    let file = FactKey::builder()
        .element(Element::new(
            current_input(),
            precision_binary_model::StageAddress::FileImage(
                precision_binary_model::FileOffset::new(0x1000),
            ),
        ))
        .kind(FactKind::Name)
        .build();
    let foreign = FactKey::builder()
        .element(Element::new(
            crate::claim_fixtures::inputs::other_input(),
            StageAddress::RuntimeImage(VirtualAddress::new(0x1000)),
        ))
        .kind(FactKind::Name)
        .build();
    let independent = FactKey::builder()
        .element(Element::Type {
            type_id: precision_types::TypeId::from_digest([7; 32]),
        })
        .kind(FactKind::DataType)
        .build()
        .with_component(FactComponent::TypeSize {});
    let parameter = FactKey::builder()
        .element(runtime.element())
        .kind(FactKind::Prototype)
        .build()
        .with_component(FactComponent::Parameter {
            index: precision_abi::ParameterIndex::new(0),
        });
    let other_parameter = FactKey::builder()
        .element(runtime.element())
        .kind(FactKind::Prototype)
        .build()
        .with_component(FactComponent::Parameter {
            index: precision_abi::ParameterIndex::new(1),
        });
    let slots = [
        runtime,
        file,
        foreign,
        independent,
        parameter,
        other_parameter,
    ];
    let claims: Vec<_> = slots
        .iter()
        .enumerate()
        .map(|(index, &slot)| {
            Spec::new(
                0x3000 + index as u64,
                primary("derived"),
                SourceClass::AnalysisHeuristic,
            )
            .dependencies(vec![slot])
            .build()
        })
        .collect();
    let index = DependencyIndex::new(&claims);
    for (&slot, claim) in slots.iter().zip(&claims) {
        assert_eq!(index.invalidated(&[slot, slot]), [claim.id()]);
    }
}

proptest! {
    #[test]
    fn closure_matches_independent_boolean_graph_reachability(
        edges in prop::collection::vec((0_u8..8, 0_u8..8), 0..40),
        changed in prop::collection::vec(0_u8..8, 0..12),
    ) {
        let claims: Vec<_> = (0_u8..8).map(|output| {
            Spec::new(u64::from(output), primary("derived"), SourceClass::AnalysisHeuristic)
                .dependencies(edges.iter().filter(|(_, target)| *target==output)
                    .map(|(read, _)| name_slot(u64::from(*read))).collect()).build()
        }).collect();
        let mut reachable = [[false; 8]; 8];
        for &(read, output) in &edges { reachable[usize::from(read)][usize::from(output)] = true; }
        for via in 0..8 {
            for read in 0..8 {
                for output in 0..8 {
                    reachable[read][output] |= reachable[read][via] && reachable[via][output];
                }
            }
        }
        let expected: BTreeSet<_> = (0..8).filter(|&output| {
            changed.iter().any(|read| reachable[usize::from(*read)][output])
        }).map(|output| claims[output].id()).collect();
        let changed: Vec<_> = changed.into_iter().map(|read| name_slot(u64::from(read))).collect();
        let index = DependencyIndex::new(&claims);
        prop_assert_eq!(index.invalidated(&changed), expected.into_iter().collect::<Vec<_>>());
        prop_assert_eq!(index, DependencyIndex::new(claims.iter().rev().chain(&claims)));
    }
}

#[test]
fn cycles_self_reads_and_diamond_paths_schedule_each_assertion_once() {
    let dependencies = [vec![0, 2], vec![0], vec![1], vec![1, 2], vec![4]];
    let claims: Vec<_> = dependencies
        .into_iter()
        .enumerate()
        .map(|(output, reads)| {
            Spec::new(
                output as u64,
                primary("derived"),
                SourceClass::BinaryDerivedProof,
            )
            .dependencies(reads.into_iter().map(name_slot).collect())
            .build()
        })
        .collect();
    let index = DependencyIndex::new(&claims);
    let expected: BTreeSet<_> = claims.iter().take(4).map(Claim::id).collect();
    assert_eq!(
        index.invalidated(&[name_slot(0)]),
        expected.into_iter().collect::<Vec<_>>()
    );
    assert_eq!(index.invalidated(&[name_slot(4)]), [claims[4].id()]);
    assert_eq!(index.invalidated(&[]), []);
}
