//! Which claim of one fact slot outranks a claim of another.

use precision_attribution::{AttributionRecord, AuthorName, ClientName, TrackingLevel};
use precision_binary_model::{StageAddress, VirtualAddress};
use precision_claims::{
    Claim, CrossReference, CrossReferenceKind, FactKind, FactValue, KindPolicy, Membership,
    NativeReference, OverrideTarget, Policy, PolicyOverride, RankEntry, ReferenceAssertion,
    SetAssertion, SetExtent, SourceClass, refutes_closed_set,
};

use crate::common::claim;

/// The instruction every claim is about.
const INSTRUCTION: u64 = 0x1000;

fn address(position: u64) -> StageAddress {
    StageAddress::RuntimeImage(VirtualAddress::new(position))
}

/// A claim of `source` that lists `target` as the only call target of the instruction.
fn call_set(source: SourceClass, target: u64) -> Claim {
    claim(
        INSTRUCTION,
        FactValue::CallTargets {
            targets: SetAssertion::builder()
                .members(std::iter::once(address(target)).collect())
                .extent(SetExtent::Closed)
                .build(),
        },
        source,
    )
}

/// A claim of `source` that states a call from the instruction to `target`.
fn call_reference(source: SourceClass, target: u64) -> Claim {
    claim(
        INSTRUCTION,
        FactValue::CrossReferences {
            assertion: ReferenceAssertion::builder()
                .reference(
                    CrossReference::builder()
                        .target(address(target))
                        .kind(CrossReferenceKind::Call)
                        .build(),
                )
                .membership(Membership::Included)
                .build(),
        },
        source,
    )
}

fn outranks(first: &Claim, second: &Claim) -> bool {
    Policy::default().outranks(first.content(), second.content())
}

#[test]
fn a_call_set_of_a_model_outranks_neither_a_human_nor_a_proven_reference() {
    let closed = call_set(SourceClass::LlmDecision, 9);
    for source in [SourceClass::HumanDecision, SourceClass::BinaryDerivedProof] {
        let stated = call_reference(source, 7);
        assert!(!outranks(&closed, &stated), "{source:?}");
        assert!(outranks(&stated, &closed), "{source:?}");
    }
}

#[test]
fn a_human_call_set_outranks_every_reference_but_a_human_one() {
    let closed = call_set(SourceClass::HumanDecision, 9);
    for source in [
        SourceClass::BinaryDerivedProof,
        SourceClass::DynamicObservation,
        SourceClass::DebugInformation,
        SourceClass::ForeignImport,
    ] {
        assert!(outranks(&closed, &call_reference(source, 7)), "{source:?}");
    }
    assert!(!outranks(
        &closed,
        &call_reference(SourceClass::HumanDecision, 7)
    ));
}

/// The call-target policy ranks no foreign import: the reference policy then compares the two.
#[test]
fn the_policy_of_the_other_slot_compares_what_the_first_does_not_rank() {
    let imported = call_reference(SourceClass::ForeignImport, 7);

    assert!(outranks(
        &call_set(SourceClass::BinaryDerivedProof, 9),
        &imported
    ));
    assert!(!outranks(&call_set(SourceClass::LlmDecision, 9), &imported));
}

#[test]
fn a_claim_does_not_outrank_one_of_its_own_source_and_evidence() {
    let stated = call_reference(SourceClass::DebugInformation, 7);

    assert!(!outranks(
        &call_set(SourceClass::DebugInformation, 9),
        &stated
    ));
}

/// A ranking that places a model above a proof.
fn models_first(kind: FactKind) -> KindPolicy {
    KindPolicy::builder()
        .combiner(Policy::default().base(kind).combiner())
        .ranking(vec![
            RankEntry::any(SourceClass::LlmDecision),
            RankEntry::any(SourceClass::BinaryDerivedProof),
        ])
        .build()
}

/// The default policy with `ranking` in force for `target`.
fn overridden(target: OverrideTarget, ranking: KindPolicy) -> Policy {
    let decided_by = AttributionRecord::builder()
        .client(ClientName::new("test").unwrap())
        .author(AuthorName::new("alice").unwrap())
        .build();
    Policy::default()
        .with_override(
            PolicyOverride::builder()
                .target(target)
                .policy(ranking)
                .decided_by(TrackingLevel::Complete.project(&decided_by))
                .build(),
        )
        .unwrap()
}

#[test]
fn an_override_of_a_kind_ranks_the_claims_that_outrank() {
    let closed = call_set(SourceClass::LlmDecision, 9);
    let proven = call_reference(SourceClass::BinaryDerivedProof, 7);
    let policy = overridden(
        OverrideTarget::Kind {
            kind: FactKind::CallTargets,
        },
        models_first(FactKind::CallTargets),
    );

    assert!(!outranks(&closed, &proven));
    assert!(policy.outranks(closed.content(), proven.content()));
    assert!(!policy.outranks(proven.content(), closed.content()));
}

#[test]
fn an_override_of_one_address_ranks_the_claims_of_that_address_only() {
    let closed = call_set(SourceClass::LlmDecision, 9);
    let proven = call_reference(SourceClass::BinaryDerivedProof, 7);
    let here = overridden(
        OverrideTarget::Fact {
            fact: closed.content().fact(),
        },
        models_first(FactKind::CallTargets),
    );
    let elsewhere = overridden(
        OverrideTarget::Fact {
            fact: claim(
                INSTRUCTION + 1,
                closed.content().value().clone(),
                SourceClass::LlmDecision,
            )
            .content()
            .fact(),
        },
        models_first(FactKind::CallTargets),
    );

    assert!(here.outranks(closed.content(), proven.content()));
    assert!(!elsewhere.outranks(closed.content(), proven.content()));
}

/// A call-target ranking with no foreign import leaves the comparison to the reference ranking, as overridden.
#[test]
fn an_override_of_the_other_slot_ranks_what_the_first_does_not() {
    let closed = call_set(SourceClass::LlmDecision, 9);
    let imported = call_reference(SourceClass::ForeignImport, 7);
    let models_above_imports = KindPolicy::builder()
        .combiner(Policy::default().base(FactKind::CrossReferences).combiner())
        .ranking(vec![
            RankEntry::any(SourceClass::LlmDecision),
            RankEntry::any(SourceClass::ForeignImport),
        ])
        .build();
    let policy = overridden(
        OverrideTarget::Fact {
            fact: imported.content().fact(),
        },
        models_above_imports,
    );

    assert!(!outranks(&closed, &imported));
    assert!(policy.outranks(closed.content(), imported.content()));
}

#[test]
fn a_statement_without_a_claim_is_ranked_as_its_claim_would_be() {
    let proven = call_reference(SourceClass::BinaryDerivedProof, 7);
    for source in [SourceClass::LlmDecision, SourceClass::HumanDecision] {
        let closed = call_set(source, 9);
        assert_eq!(
            Policy::default().outranks_statement(
                closed.content(),
                &proven.content().fact(),
                NativeReference::SOURCE,
                NativeReference::EVIDENCE,
            ),
            outranks(&closed, &proven),
            "{source:?}"
        );
    }
}

#[test]
fn an_observation_and_a_proof_refute_a_closed_set_no_human_closed() {
    for witness in SourceClass::ALL {
        let witnesses = matches!(
            witness,
            SourceClass::DynamicObservation | SourceClass::BinaryDerivedProof
        );
        for closing in SourceClass::ALL {
            assert_eq!(
                refutes_closed_set(witness, closing),
                witnesses && closing != SourceClass::HumanDecision,
                "{witness:?} {closing:?}"
            );
        }
    }
}
