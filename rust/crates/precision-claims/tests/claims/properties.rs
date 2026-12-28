//! Properties of the resolver over arbitrary sets of claims.

use std::collections::BTreeSet;

use precision_claims::{
    Claim, ClaimId, ClaimStanding, Combiner, ConflictOutcome, EffectiveValue, EvidenceClass,
    FactKind, KindPolicy, Policy, PrimaryName, RankEntry, SourceClass, resolve,
};
use proptest::prelude::*;

use crate::claim_fixtures::inputs::{current_input, other_input};
use crate::common::{Spec, alias, comment, name_slot, primary};

const NAMES: [&str; 4] = ["alpha", "beta", "gamma", "delta"];
const EVIDENCE: [EvidenceClass; 3] = [
    EvidenceClass::Exact,
    EvidenceClass::Reanchored,
    EvidenceClass::Unanchored,
];
const AUTHORS: [&str; 3] = ["author-a", "author-b", "author-c"];

/// Roles a generated claim may take: 0 primary name, 1 alias, 2 comment.
fn claim_with_roles(roles: Vec<usize>, first_class: usize) -> impl Strategy<Value = Claim> {
    (
        1_u64..=3,
        0..NAMES.len(),
        prop::sample::select(roles),
        first_class..SourceClass::ALL.len(),
        0..EVIDENCE.len(),
        0_usize..2,
        0..AUTHORS.len(),
        0_usize..4,
    )
        .prop_map(
            |(element, name, role, source, evidence, elsewhere, author, retraction)| {
                let value = match role {
                    0 => primary(NAMES[name]),
                    1 => alias(NAMES[name]),
                    _ => comment(NAMES[name]),
                };
                let mut spec = Spec::new(element * 0x1000, value, SourceClass::ALL[source])
                    .evidence(EVIDENCE[evidence])
                    .by(AUTHORS[author]);
                if elsewhere == 1 {
                    spec = spec.on(other_input());
                }
                if retraction == 0 {
                    spec = spec.retracted();
                }
                spec.build()
            },
        )
}

fn any_claim() -> impl Strategy<Value = Claim> {
    claim_with_roles(vec![0, 1, 2], 0)
}

fn automatic_claim() -> impl Strategy<Value = Claim> {
    claim_with_roles(vec![0, 1, 2], 1)
}

/// Policy whose name ranking lists any subset of the source classes in any order and any evidence restriction.
fn any_name_policy() -> impl Strategy<Value = Policy> {
    let entry = (
        0..SourceClass::ALL.len(),
        prop::option::of(0..EVIDENCE.len()),
    )
        .prop_map(|(source, evidence)| match evidence {
            Some(evidence) => RankEntry::only()
                .source(SourceClass::ALL[source])
                .evidence(EVIDENCE[evidence])
                .build(),
            None => RankEntry::any(SourceClass::ALL[source]),
        });
    prop::collection::vec(entry, 0..14).prop_map(|ranking| {
        let base = Policy::default();
        Policy::builder()
            .names(
                KindPolicy::builder()
                    .combiner(Combiner::PrimaryWithAliases)
                    .ranking(ranking)
                    .build(),
            )
            .comments(base.base(FactKind::Comment).clone())
            .build()
            .expect("a policy with suiting combiners")
    })
}

fn resolve_default(claims: &[Claim]) -> precision_claims::Resolution {
    resolve(claims, &Policy::default(), &[current_input()])
}

proptest! {
    #[test]
    fn the_resolution_does_not_depend_on_the_order_or_the_repetition_of_the_claims(
        (claims, shuffled) in prop::collection::vec(any_claim(), 0..12)
            .prop_flat_map(|claims| (Just(claims.clone()), Just(claims).prop_shuffle()))
    ) {
        let mut repeated = shuffled.clone();
        repeated.extend(claims.iter().take(3).cloned());
        let expected = resolve_default(&claims);
        prop_assert_eq!(&expected, &resolve_default(&shuffled));
        prop_assert_eq!(&expected, &resolve_default(&repeated));
        prop_assert_eq!(&expected, &resolve_default(&claims));
    }

    #[test]
    fn a_human_decision_is_never_displaced_by_an_automatic_source_whatever_the_policy(
        others in prop::collection::vec(automatic_claim(), 0..12),
        policy in any_name_policy(),
    ) {
        let human = Spec::new(0x1000, primary("chosen-by-a-human"), SourceClass::HumanDecision)
            .build();
        let mut claims = others;
        claims.push(human.clone());

        let resolution = resolve(&claims, &policy, &[current_input()]);

        let fact = resolution.fact(&name_slot(0x1000)).expect("the human claim is on this slot");
        let EffectiveValue::Name { primary: effective, .. } = fact.value() else {
            return Err(TestCaseError::fail("a name slot holds names"));
        };
        let PrimaryName::Resolved { name } = effective else {
            return Err(TestCaseError::fail("the human decision must resolve the primary name"));
        };
        prop_assert_eq!(name.name().as_str(), "chosen-by-a-human");
        prop_assert_eq!(fact.standings().get(&human.id()), Some(&ClaimStanding::Effective));
    }

    #[test]
    fn arbitration_deletes_no_claim(claims in prop::collection::vec(any_claim(), 0..16)) {
        let resolution = resolve_default(&claims);

        let expected: BTreeSet<ClaimId> = claims.iter().map(Claim::id).collect();
        let placed: BTreeSet<ClaimId> = resolution
            .facts()
            .iter()
            .flat_map(|fact| fact.standings().keys().copied())
            .collect();
        prop_assert_eq!(&placed, &expected);
        for claim in &claims {
            let fact = resolution
                .fact(&claim.content().fact())
                .expect("every claim lands on its own slot");
            prop_assert!(fact.standings().contains_key(&claim.id()));
        }
        let total: usize = resolution.facts().iter().map(|fact| fact.standings().len()).sum();
        prop_assert_eq!(total, expected.len());
    }

    #[test]
    fn aliases_raise_no_conflict(claims in prop::collection::vec(claim_with_roles(vec![1], 0), 0..12)) {
        prop_assert!(resolve_default(&claims).conflicts().is_empty());
    }

    #[test]
    fn comments_raise_no_conflict(claims in prop::collection::vec(claim_with_roles(vec![2], 0), 0..12)) {
        prop_assert!(resolve_default(&claims).conflicts().is_empty());
    }

    #[test]
    fn two_primary_names_from_equal_evidence_leave_the_value_unresolved(
        rank in 0_usize..RANKED_NAME_SOURCES.len(),
    ) {
        let (source, evidence) = RANKED_NAME_SOURCES[rank];
        let first = Spec::new(0x1000, primary("alpha"), source).evidence(evidence).by("one").build();
        let second = Spec::new(0x1000, primary("beta"), source).evidence(evidence).by("two").build();

        let resolution = resolve_default(&[first.clone(), second.clone()]);

        let fact = resolution.fact(&name_slot(0x1000)).expect("the slot has claims");
        let EffectiveValue::Name { primary: effective, .. } = fact.value() else {
            return Err(TestCaseError::fail("a name slot holds names"));
        };
        let two_candidates = matches!(
            effective,
            PrimaryName::Unresolved { candidates } if candidates.len() == 2
        );
        prop_assert!(two_candidates);
        let [conflict] = resolution.conflicts() else {
            return Err(TestCaseError::fail("exactly one conflict expected"));
        };
        prop_assert_eq!(conflict.outcome(), &ConflictOutcome::Unresolved);
        let mut both = vec![first.id(), second.id()];
        both.sort_unstable();
        prop_assert_eq!(conflict.claims(), both.as_slice());
    }

    #[test]
    fn every_conflict_names_claims_that_exist_on_its_slot(
        claims in prop::collection::vec(any_claim(), 0..16)
    ) {
        let resolution = resolve_default(&claims);
        for conflict in resolution.conflicts() {
            let fact = resolution.fact(&conflict.fact()).expect("the slot of a conflict is resolved");
            prop_assert!(conflict.claims().len() >= 2);
            for id in conflict.claims() {
                prop_assert!(fact.standings().contains_key(id));
            }
            if let ConflictOutcome::Chosen { claims: winners } = conflict.outcome() {
                prop_assert!(winners.iter().all(|id| conflict.claims().contains(id)));
            }
        }
    }
}

/// Pairs of source class and evidence class the default name policy ranks.
const RANKED_NAME_SOURCES: [(SourceClass, EvidenceClass); 9] = [
    (SourceClass::HumanDecision, EvidenceClass::Exact),
    (SourceClass::DebugInformation, EvidenceClass::Exact),
    (SourceClass::BinaryDerivedProof, EvidenceClass::Reanchored),
    (SourceClass::LibrarySignature, EvidenceClass::Exact),
    (SourceClass::DebugInformation, EvidenceClass::Reanchored),
    (SourceClass::ForeignImport, EvidenceClass::Unanchored),
    (SourceClass::LlmDecision, EvidenceClass::Exact),
    (SourceClass::AnalysisHeuristic, EvidenceClass::Unanchored),
    (SourceClass::LlmSuggestion, EvidenceClass::Reanchored),
];
