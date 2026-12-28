//! Arbitration scenarios, each written from the decided behaviour of the fact store.

use precision_attribution::{AttributionRecord, AuthorName, ClientName, TrackingLevel};
use precision_claims::{
    Claim, ClaimStanding, Combiner, CommentGroup, ConflictCategory, ConflictOutcome,
    EffectiveValue, EvidenceClass, FactKey, FactKind, KindPolicy, OverrideTarget, Policy,
    PolicyOverride, PrimaryName, RankEntry, Resolution, SourceClass, resolve,
};

use crate::claim_fixtures::inputs::{current_input, element_of, other_input};
use crate::common::{Spec, alias, claim, comment, comment_slot, name_slot, primary};

fn run(claims: &[Claim]) -> Resolution {
    resolve(claims, &Policy::default(), &[current_input()])
}

fn primary_at(resolution: &Resolution, address: u64) -> &PrimaryName {
    let fact = resolution
        .fact(&name_slot(address))
        .expect("the slot has claims");
    match fact.value() {
        EffectiveValue::Name { primary, .. } => primary,
        EffectiveValue::DataType { .. }
        | EffectiveValue::Prototype { .. }
        | EffectiveValue::CallingConvention { .. }
        | EffectiveValue::Comments { .. }
        | EffectiveValue::NoReturn { .. }
        | EffectiveValue::FunctionBoundaries { .. }
        | EffectiveValue::CallTargets { .. }
        | EffectiveValue::CrossReferences { .. }
        | EffectiveValue::SwitchLayout { .. }
        | EffectiveValue::SwitchTargets { .. } => {
            panic!("a name slot holds names")
        }
    }
}

fn resolved_name(resolution: &Resolution, address: u64) -> String {
    match primary_at(resolution, address) {
        PrimaryName::Resolved { name } => name.name().as_str().to_owned(),
        other => panic!("expected a resolved primary name, found {other:?}"),
    }
}

fn standing(resolution: &Resolution, address: u64, claim: &Claim) -> ClaimStanding {
    *resolution
        .fact(&name_slot(address))
        .expect("the slot has claims")
        .standings()
        .get(&claim.id())
        .expect("every claim has a standing")
}

#[test]
fn a_better_ranked_source_decides_the_primary_name_and_the_loser_is_kept() {
    let debug = claim(0x1000, primary("WinMain"), SourceClass::DebugInformation);
    let heuristic = claim(0x1000, primary("sub_1000"), SourceClass::AnalysisHeuristic);
    let resolution = run(&[heuristic.clone(), debug.clone()]);

    assert_eq!(resolved_name(&resolution, 0x1000), "WinMain");
    assert_eq!(
        standing(&resolution, 0x1000, &debug),
        ClaimStanding::Effective
    );
    assert_eq!(
        standing(&resolution, 0x1000, &heuristic),
        ClaimStanding::Overruled
    );
    let [conflict] = resolution.conflicts() else {
        panic!("one conflict expected");
    };
    assert_eq!(conflict.category(), ConflictCategory::EvidenceDisagreement);
    assert_eq!(
        conflict.outcome(),
        &ConflictOutcome::Chosen {
            claims: vec![debug.id()]
        }
    );
    assert_eq!(conflict.claims().len(), 2);
}

#[test]
fn a_human_decision_is_never_displaced_by_an_automatic_source_and_the_contest_is_recorded() {
    let human = claim(0x1000, primary("renamed"), SourceClass::HumanDecision);
    let debug = claim(0x1000, primary("WinMain"), SourceClass::DebugInformation);
    let proof = claim(0x1000, primary("entry"), SourceClass::BinaryDerivedProof);
    let resolution = run(&[debug.clone(), proof, human.clone()]);

    assert_eq!(resolved_name(&resolution, 0x1000), "renamed");
    assert_eq!(
        standing(&resolution, 0x1000, &human),
        ClaimStanding::Effective
    );
    assert_eq!(
        standing(&resolution, 0x1000, &debug),
        ClaimStanding::Overruled
    );
    let [conflict] = resolution.conflicts() else {
        panic!("one conflict expected");
    };
    assert_eq!(conflict.category(), ConflictCategory::DecisionContested);
}

#[test]
fn a_policy_that_omits_the_human_decision_still_pins_it() {
    let heuristics_only = KindPolicy::builder()
        .combiner(Combiner::PrimaryWithAliases)
        .ranking(vec![RankEntry::any(SourceClass::AnalysisHeuristic)])
        .build();
    let record = AttributionRecord::builder()
        .client(ClientName::new("cli").unwrap())
        .author(AuthorName::new("operator").unwrap())
        .build();
    let policy = Policy::builder()
        .names(heuristics_only.clone())
        .comments(Policy::default().base(FactKind::Comment).clone())
        .overrides(vec![
            PolicyOverride::builder()
                .target(OverrideTarget::Kind {
                    kind: FactKind::Name,
                })
                .policy(heuristics_only)
                .decided_by(TrackingLevel::Complete.project(&record))
                .build(),
        ])
        .build()
        .unwrap();
    let human = claim(0x1000, primary("renamed"), SourceClass::HumanDecision);
    let heuristic = claim(0x1000, primary("sub_1000"), SourceClass::AnalysisHeuristic);

    let resolution = resolve(&[heuristic, human], &policy, &[current_input()]);

    assert_eq!(resolved_name(&resolution, 0x1000), "renamed");
}

#[test]
fn equal_evidence_for_two_primary_names_leaves_the_value_unresolved_whatever_the_order() {
    let first = Spec::new(0x1000, primary("alpha"), SourceClass::DebugInformation)
        .by("one")
        .build();
    let second = Spec::new(0x1000, primary("beta"), SourceClass::DebugInformation)
        .by("two")
        .build();

    for claims in [
        [first.clone(), second.clone()],
        [second.clone(), first.clone()],
    ] {
        let resolution = run(&claims);
        assert!(matches!(
            primary_at(&resolution, 0x1000),
            PrimaryName::Unresolved { candidates } if candidates.len() == 2
        ));
        assert_eq!(standing(&resolution, 0x1000, &first), ClaimStanding::Tied);
        assert_eq!(standing(&resolution, 0x1000, &second), ClaimStanding::Tied);
        let [conflict] = resolution.conflicts() else {
            panic!("one conflict expected");
        };
        assert_eq!(conflict.outcome(), &ConflictOutcome::Unresolved);
        assert_eq!(conflict.category(), ConflictCategory::EvidenceDisagreement);
    }
}

#[test]
fn two_human_decisions_that_differ_are_a_tie_not_an_arrival_order_choice() {
    let first = Spec::new(0x1000, primary("alpha"), SourceClass::HumanDecision)
        .by("one")
        .build();
    let second = Spec::new(0x1000, primary("beta"), SourceClass::HumanDecision)
        .by("two")
        .build();

    let resolution = run(&[first, second]);

    assert!(matches!(
        primary_at(&resolution, 0x1000),
        PrimaryName::Unresolved { .. }
    ));
}

#[test]
fn a_tie_among_human_decisions_is_a_conflict_that_interrupts_by_default() {
    let first = Spec::new(0x1000, primary("alpha"), SourceClass::HumanDecision)
        .by("one")
        .build();
    let second = Spec::new(0x1000, primary("beta"), SourceClass::HumanDecision)
        .by("two")
        .build();
    let heuristic = claim(0x1000, primary("sub_1000"), SourceClass::AnalysisHeuristic);

    let resolution = run(&[first, second, heuristic]);

    let [conflict] = resolution.conflicts() else {
        panic!("one conflict expected");
    };
    assert_eq!(
        conflict.category(),
        ConflictCategory::HumanDecisionsDisagree
    );
    assert_eq!(conflict.outcome(), &ConflictOutcome::Unresolved);
    assert!(conflict.category().interrupts_by_default());
}

#[test]
fn an_evidence_disagreement_is_listed_without_interrupting_the_user() {
    let debug = claim(0x1000, primary("WinMain"), SourceClass::DebugInformation);
    let heuristic = claim(0x1000, primary("sub_1000"), SourceClass::AnalysisHeuristic);

    let resolution = run(&[debug, heuristic]);

    let [conflict] = resolution.conflicts() else {
        panic!("one conflict expected");
    };
    assert_eq!(conflict.category(), ConflictCategory::EvidenceDisagreement);
    assert!(!conflict.category().interrupts_by_default());
}

#[test]
fn an_automatic_claim_against_a_human_decision_interrupts_by_default() {
    let human = claim(0x1000, primary("renamed"), SourceClass::HumanDecision);
    let debug = claim(0x1000, primary("WinMain"), SourceClass::DebugInformation);

    let resolution = run(&[human, debug]);

    let [conflict] = resolution.conflicts() else {
        panic!("one conflict expected");
    };
    assert!(conflict.category().interrupts_by_default());
}

#[test]
fn a_stronger_evidence_class_breaks_a_tie_inside_one_ranking_entry() {
    let exact = Spec::new(0x1000, primary("alpha"), SourceClass::AnalysisHeuristic)
        .evidence(EvidenceClass::Exact)
        .build();
    let weak = Spec::new(0x1000, primary("beta"), SourceClass::AnalysisHeuristic)
        .evidence(EvidenceClass::Unanchored)
        .build();

    let resolution = run(&[weak.clone(), exact]);

    assert_eq!(resolved_name(&resolution, 0x1000), "alpha");
    assert_eq!(
        standing(&resolution, 0x1000, &weak),
        ClaimStanding::Overruled
    );
}

#[test]
fn the_same_name_from_two_producers_is_supported_by_both_and_raises_no_conflict() {
    let debug = claim(0x1000, primary("WinMain"), SourceClass::DebugInformation);
    let signature = claim(0x1000, primary("WinMain"), SourceClass::LibrarySignature);

    let resolution = run(&[debug.clone(), signature.clone()]);

    let PrimaryName::Resolved { name } = primary_at(&resolution, 0x1000) else {
        panic!("a resolved primary name expected");
    };
    let mut supporters = vec![debug.id(), signature.id()];
    supporters.sort_unstable();
    assert_eq!(name.claims(), supporters);
    assert_eq!(
        standing(&resolution, 0x1000, &signature),
        ClaimStanding::Effective
    );
    assert_eq!(resolution.conflicts(), []);
}

#[test]
fn aliases_of_one_body_raise_no_conflict_and_the_primary_name_is_not_repeated_among_them() {
    let main = claim(0x1000, primary("ilog"), SourceClass::DebugInformation);
    let folded = claim(0x1000, alias("ilog2"), SourceClass::LibrarySignature);
    let same = claim(0x1000, alias("ilog"), SourceClass::LibrarySignature);
    let third = claim(0x1000, alias("_ilog_fold"), SourceClass::ForeignImport);

    let resolution = run(&[main, folded.clone(), same.clone(), third]);

    assert_eq!(resolution.conflicts(), []);
    let fact = resolution.fact(&name_slot(0x1000)).unwrap();
    let EffectiveValue::Name { aliases, .. } = fact.value() else {
        panic!("a name slot holds names");
    };
    let names: Vec<&str> = aliases.iter().map(|alias| alias.name().as_str()).collect();
    assert_eq!(names, ["_ilog_fold", "ilog2"]);
    assert_eq!(
        standing(&resolution, 0x1000, &same),
        ClaimStanding::Effective
    );
    assert_eq!(
        standing(&resolution, 0x1000, &folded),
        ClaimStanding::Effective
    );
}

#[test]
fn aliases_without_a_primary_leave_the_primary_absent() {
    let resolution = run(&[claim(0x1000, alias("other"), SourceClass::LibrarySignature)]);
    assert_eq!(primary_at(&resolution, 0x1000), &PrimaryName::Absent);
}

#[test]
fn a_claim_about_an_input_not_under_analysis_is_inapplicable_and_raises_no_conflict() {
    let matching = Spec::new(0x1000, primary("WinMain"), SourceClass::DebugInformation).build();
    let elsewhere = Spec::new(0x1000, primary("OtherMain"), SourceClass::DebugInformation)
        .on(other_input())
        .by("other")
        .build();

    let resolution = run(&[matching, elsewhere.clone()]);

    assert_eq!(resolved_name(&resolution, 0x1000), "WinMain");
    let other_slot = FactKey::builder()
        .element(element_of(other_input(), 0x1000))
        .kind(FactKind::Name)
        .build();
    assert_eq!(
        resolution
            .fact(&other_slot)
            .expect("the slot of the other input has claims")
            .standings()
            .get(&elsewhere.id()),
        Some(&ClaimStanding::Inapplicable)
    );
    assert_eq!(resolution.conflicts(), []);
}

#[test]
fn the_facts_of_two_inputs_under_analysis_never_compete() {
    let here = Spec::new(0x1000, primary("WinMain"), SourceClass::DebugInformation).build();
    let there = Spec::new(0x1000, primary("OtherMain"), SourceClass::DebugInformation)
        .on(other_input())
        .build();

    let resolution = resolve(
        &[here, there.clone()],
        &Policy::default(),
        &[current_input(), other_input()],
    );

    assert_eq!(resolved_name(&resolution, 0x1000), "WinMain");
    let other_slot = FactKey::builder()
        .element(element_of(other_input(), 0x1000))
        .kind(FactKind::Name)
        .build();
    let fact = resolution
        .fact(&other_slot)
        .expect("the slot of the other input has claims");
    assert_eq!(
        fact.standings().get(&there.id()),
        Some(&ClaimStanding::Effective)
    );
    assert_eq!(resolution.conflicts(), []);
}

#[test]
fn a_retracted_claim_takes_no_part_but_stays_listed() {
    let retracted = Spec::new(0x1000, primary("old"), SourceClass::DebugInformation)
        .retracted()
        .build();
    let heuristic = claim(0x1000, primary("sub_1000"), SourceClass::AnalysisHeuristic);

    let resolution = run(&[retracted.clone(), heuristic]);

    assert_eq!(resolved_name(&resolution, 0x1000), "sub_1000");
    assert_eq!(
        standing(&resolution, 0x1000, &retracted),
        ClaimStanding::Retracted
    );
    assert_eq!(resolution.conflicts(), []);
}

#[test]
fn a_claim_given_active_and_retracted_counts_as_retracted() {
    let active = Spec::new(0x1000, primary("name"), SourceClass::DebugInformation).build();
    let retracted = active.clone().retracted();

    for claims in [
        [active.clone(), retracted.clone()],
        [retracted.clone(), active],
    ] {
        let resolution = run(&claims);
        assert_eq!(primary_at(&resolution, 0x1000), &PrimaryName::Absent);
        assert_eq!(
            standing(&resolution, 0x1000, &retracted),
            ClaimStanding::Retracted
        );
    }
}

#[test]
fn a_claim_of_a_class_the_policy_does_not_rank_for_names_is_listed_as_unranked() {
    let library = claim(0x1000, primary("typed"), SourceClass::TypeLibrary);

    let resolution = run(std::slice::from_ref(&library));

    assert_eq!(primary_at(&resolution, 0x1000), &PrimaryName::Absent);
    assert_eq!(
        standing(&resolution, 0x1000, &library),
        ClaimStanding::Unranked
    );
}

#[test]
fn elements_are_arbitrated_independently() {
    let first = claim(0x1000, primary("one"), SourceClass::AnalysisHeuristic);
    let second = claim(0x2000, primary("two"), SourceClass::AnalysisHeuristic);

    let resolution = run(&[first, second]);

    assert_eq!(resolved_name(&resolution, 0x1000), "one");
    assert_eq!(resolved_name(&resolution, 0x2000), "two");
    assert_eq!(resolution.facts().len(), 2);
}

#[test]
fn an_element_without_claims_has_no_resolved_fact() {
    let resolution = run(&[]);
    assert!(resolution.fact(&name_slot(0x1000)).is_none());
    assert_eq!(resolution.facts(), []);
}

#[test]
fn every_comment_is_kept_grouped_by_source_with_the_human_group_first_and_never_conflicts() {
    let heuristic = claim(
        0x1000,
        comment("looks like a loop"),
        SourceClass::AnalysisHeuristic,
    );
    let human_a = Spec::new(0x1000, comment("entry point"), SourceClass::HumanDecision)
        .by("one")
        .build();
    let human_b = Spec::new(0x1000, comment("checked"), SourceClass::HumanDecision)
        .by("two")
        .build();
    let proof = claim(
        0x1000,
        comment("called from CRT"),
        SourceClass::BinaryDerivedProof,
    );

    let resolution = run(&[heuristic, human_a, proof, human_b]);

    let fact = resolution.fact(&comment_slot(0x1000)).unwrap();
    let EffectiveValue::Comments { groups } = fact.value() else {
        panic!("a comment slot holds comments");
    };
    let sources: Vec<SourceClass> = groups.iter().map(CommentGroup::source).collect();
    assert_eq!(
        sources,
        [
            SourceClass::HumanDecision,
            SourceClass::BinaryDerivedProof,
            SourceClass::AnalysisHeuristic
        ]
    );
    assert_eq!(groups.first().unwrap().entries().len(), 2);
    assert_eq!(resolution.conflicts(), []);
    assert!(
        fact.standings()
            .values()
            .all(|standing| *standing == ClaimStanding::Effective)
    );
}

#[test]
fn a_comment_claim_about_an_input_not_under_analysis_is_not_kept() {
    let mismatched = Spec::new(0x1000, comment("stale"), SourceClass::DebugInformation)
        .on(other_input())
        .build();

    let resolution = run(std::slice::from_ref(&mismatched));

    let slot = FactKey::builder()
        .element(element_of(other_input(), 0x1000))
        .kind(FactKind::Comment)
        .build();
    let fact = resolution.fact(&slot).unwrap();
    let EffectiveValue::Comments { groups } = fact.value() else {
        panic!("a comment slot holds comments");
    };
    assert_eq!(groups.as_slice(), []);
    assert_eq!(
        fact.standings().get(&mismatched.id()),
        Some(&ClaimStanding::Inapplicable)
    );
}

#[test]
fn a_fact_override_changes_the_ranking_of_one_slot_only() {
    let record = AttributionRecord::builder()
        .client(ClientName::new("cli").unwrap())
        .author(AuthorName::new("operator").unwrap())
        .build();
    let heuristic_first = KindPolicy::builder()
        .combiner(Combiner::PrimaryWithAliases)
        .ranking(vec![
            RankEntry::any(SourceClass::AnalysisHeuristic),
            RankEntry::any(SourceClass::DebugInformation),
        ])
        .build();
    let base = Policy::default();
    let policy = Policy::builder()
        .names(base.base(FactKind::Name).clone())
        .comments(base.base(FactKind::Comment).clone())
        .overrides(vec![
            PolicyOverride::builder()
                .target(OverrideTarget::Fact {
                    fact: name_slot(0x1000),
                })
                .policy(heuristic_first)
                .decided_by(TrackingLevel::Complete.project(&record))
                .build(),
        ])
        .build()
        .unwrap();
    let claims = [
        claim(0x1000, primary("debug"), SourceClass::DebugInformation),
        claim(0x1000, primary("heuristic"), SourceClass::AnalysisHeuristic),
        claim(0x2000, primary("debug"), SourceClass::DebugInformation),
        claim(0x2000, primary("heuristic"), SourceClass::AnalysisHeuristic),
    ];

    let resolution = resolve(&claims, &policy, &[current_input()]);

    assert_eq!(resolved_name(&resolution, 0x1000), "heuristic");
    assert_eq!(resolved_name(&resolution, 0x2000), "debug");
}

#[test]
fn the_conflict_identifier_is_stable_across_runs_and_changes_with_the_claims() {
    let first = Spec::new(0x1000, primary("alpha"), SourceClass::DebugInformation)
        .by("one")
        .build();
    let second = Spec::new(0x1000, primary("beta"), SourceClass::DebugInformation)
        .by("two")
        .build();
    let third = Spec::new(0x1000, primary("gamma"), SourceClass::DebugInformation)
        .by("three")
        .build();

    let both = run(&[first.clone(), second.clone()]);
    let again = run(&[second.clone(), first.clone()]);
    let all = run(&[first, second, third]);

    assert_eq!(both.conflicts()[0].id(), again.conflicts()[0].id());
    assert_ne!(both.conflicts()[0].id(), all.conflicts()[0].id());
    assert_eq!(
        both.conflicts()[0].id().to_string().len(),
        64,
        "a conflict identifier is 64 hexadecimal characters"
    );
}
