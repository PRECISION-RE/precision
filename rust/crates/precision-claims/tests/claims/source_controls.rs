//! Source controls retain assertions and gate every contribution before arbitration.
use crate::claim_fixtures::inputs::current_input;
use crate::common::{Spec, primary};
use crate::fact_fixtures::assertions;
use precision_binary_model::{BitCount, ImageStage};
use precision_claims::*;
use precision_types::TypeId;

fn control(selector: SourceSelector, activation: SourceActivation) -> SourceActivationOverride {
    SourceActivationOverride::builder()
        .selector(selector)
        .activation(activation)
        .decided_by(
            Spec::new(0x1000, primary("review"), SourceClass::HumanDecision)
                .by("reviewer")
                .build()
                .content()
                .attribution()
                .clone(),
        )
        .build()
}
fn source(source: SourceClass) -> SourceSelector {
    SourceSelector::builder().source(source).build()
}
fn run(claims: &[Claim], policy: &Policy) -> Resolution {
    resolve(claims, policy, &[current_input()])
}
fn standing(resolution: &Resolution, claim: &Claim) -> ClaimStanding {
    resolution
        .fact(&claim.content().fact())
        .unwrap()
        .standings()[&claim.id()]
}

#[test]
fn every_source_and_fact_family_can_be_disabled_and_reenabled_without_rewriting_claims() {
    for stage in [ImageStage::FileImage, ImageStage::RuntimeImage] {
        let values = assertions(stage);
        assert_eq!(values.len(), FactKind::ALL.len());
        for class in SourceClass::ALL {
            let selector = source(class);
            let disabled = Policy::default()
                .with_source_override(control(selector.clone(), SourceActivation::Disabled));
            let enabled = disabled
                .clone()
                .with_source_override(control(selector, SourceActivation::Enabled));
            for (value, _) in &values {
                let claim = Spec::new(0x1000, value.clone(), class)
                    .in_stage(stage)
                    .build();
                let original = serde_json::to_vec(&claim).unwrap();
                let claims = std::slice::from_ref(&claim);
                let expected = run(claims, &Policy::default());
                let inactive = run(claims, &disabled);
                assert_eq!(
                    standing(&inactive, &claim),
                    ClaimStanding::Disabled,
                    "{class:?} {:?}",
                    value.kind()
                );
                assert_eq!(inactive.conflicts(), []);
                assert_eq!(run(claims, &enabled), expected);
                assert_eq!(claim.status(), ClaimStatus::Active);
                assert_eq!(serde_json::to_vec(&claim).unwrap(), original);
            }
        }
    }
}

#[test]
fn enabling_cannot_repair_image_applicability_or_retraction() {
    let valid = Spec::new(0x1000, primary("valid"), SourceClass::HumanDecision).build();
    let mismatched = Spec::new(0x1000, primary("foreign"), SourceClass::HumanDecision)
        .anchor(
            ImageAnchor::builder()
                .input(crate::claim_fixtures::inputs::other_input())
                .stage(ImageStage::RuntimeImage)
                .build(),
        )
        .build();
    let retracted = Spec::new(0x1000, primary("retracted"), SourceClass::HumanDecision)
        .retracted()
        .build();
    for activation in [SourceActivation::Disabled, SourceActivation::Enabled] {
        let policy = Policy::default()
            .with_source_override(control(source(SourceClass::HumanDecision), activation));
        let resolution = run(
            &[valid.clone(), mismatched.clone(), retracted.clone()],
            &policy,
        );
        assert_eq!(
            standing(&resolution, &mismatched),
            ClaimStanding::Inapplicable
        );
        assert_eq!(standing(&resolution, &retracted), ClaimStanding::Retracted);
        assert_eq!(
            standing(&resolution, &valid),
            match activation {
                SourceActivation::Enabled => ClaimStanding::Effective,
                SourceActivation::Disabled => ClaimStanding::Disabled,
            }
        );
        assert_eq!(resolution.conflicts(), []);
    }
}

#[test]
fn disabling_a_causal_human_resolution_restores_retained_predecessors() {
    let first = Spec::new(0x1000, primary("first"), SourceClass::HumanDecision)
        .by("alice")
        .build();
    let second = Spec::new(0x1000, primary("second"), SourceClass::HumanDecision)
        .by("bob")
        .build();
    let before = run(&[first.clone(), second.clone()], &Policy::default());
    let conflict = &before.conflicts()[0];
    let choice = Spec::new(0x1000, primary("chosen"), SourceClass::HumanDecision)
        .by("reviewer")
        .decision(
            ClaimDecision::builder()
                .conflict(conflict.id())
                .predecessors(conflict.claims().to_vec())
                .build()
                .unwrap(),
        )
        .build();
    // The resolution has a separate producer version from its retained predecessors.
    let content = choice.content();
    let choice = Claim::new(
        ClaimContent::builder()
            .bounds(&precision_resource_bounds::ResourceBounds::default())
            .element(content.element())
            .value(content.value().clone())
            .source(content.source())
            .producer(
                Producer::builder()
                    .name(content.producer().name().clone())
                    .version(ProducerVersion::new("review-1").unwrap())
                    .build(),
            )
            .attribution(content.attribution().clone())
            .evidence(content.evidence())
            .decision(content.decision().unwrap().clone())
            .build()
            .unwrap(),
    );
    let selector = SourceSelector::builder()
        .source(SourceClass::HumanDecision)
        .target(OverrideTarget::Fact {
            fact: choice.content().fact(),
        })
        .version(choice.content().producer().version().clone())
        .build();
    let claims = [first.clone(), second.clone(), choice.clone()];
    let accepted = run(&claims, &Policy::default());
    assert_eq!(standing(&accepted, &first), ClaimStanding::Overruled);
    assert_eq!(standing(&accepted, &choice), ClaimStanding::Effective);
    let disabled = Policy::default()
        .with_source_override(control(selector.clone(), SourceActivation::Disabled));
    let restored = run(&claims, &disabled);
    assert_eq!(restored.conflicts(), before.conflicts());
    assert_eq!(
        restored.fact(&first.content().fact()).unwrap().value(),
        before.fact(&first.content().fact()).unwrap().value()
    );
    assert_eq!(standing(&restored, &choice), ClaimStanding::Disabled);
    let enabled = disabled.with_source_override(control(selector, SourceActivation::Enabled));
    assert_eq!(run(&claims, &enabled), accepted);
    assert_eq!(first.status(), ClaimStatus::Active);
    assert_eq!(second.status(), ClaimStatus::Active);
}

#[test]
fn disabled_observations_stop_refuting_automatic_return_declarations() {
    let declaration = Spec::new(
        0x1000,
        FactValue::NoReturn {
            behavior: ReturnBehavior::DoesNotReturn,
        },
        SourceClass::DebugInformation,
    )
    .build();
    for class in [
        SourceClass::DynamicObservation,
        SourceClass::BinaryDerivedProof,
    ] {
        let observation = Spec::new(
            0x1000,
            FactValue::NoReturn {
                behavior: ReturnBehavior::Returns,
            },
            class,
        )
        .build();
        let claims = [declaration.clone(), observation.clone()];
        let before = run(&claims, &Policy::default());
        assert_eq!(
            before.conflicts()[0].category(),
            ConflictCategory::Refutation
        );
        let disabled = Policy::default()
            .with_source_override(control(source(class), SourceActivation::Disabled));
        let after = run(&claims, &disabled);
        assert_eq!(after.conflicts(), []);
        assert_eq!(standing(&after, &declaration), ClaimStanding::Effective);
        assert_eq!(standing(&after, &observation), ClaimStanding::Disabled);
        assert_eq!(
            after.fact(&declaration.content().fact()).unwrap().value(),
            run(std::slice::from_ref(&declaration), &Policy::default()).facts()[0].value()
        );
        assert_eq!(
            run(
                &claims,
                &disabled.with_source_override(control(source(class), SourceActivation::Enabled))
            ),
            before
        );
    }
}

#[test]
fn disabling_unranked_layout_constraints_restores_independent_type_definitions() {
    let make = |assertion, class| {
        let base = Spec::new(0x1000, FactValue::DataType { assertion }, class).build();
        let content = base.content();
        Claim::new(
            ClaimContent::builder()
                .bounds(&precision_resource_bounds::ResourceBounds::default())
                .element(Element::Type {
                    type_id: TypeId::from_digest([9; 32]),
                })
                .value(content.value().clone())
                .source(content.source())
                .producer(content.producer().clone())
                .attribution(content.attribution().clone())
                .evidence(content.evidence())
                .build()
                .unwrap(),
        )
    };
    let declared = make(
        DataTypeAssertion::Size {
            bits: BitCount::new(32),
        },
        SourceClass::DebugInformation,
    );
    let observed = make(
        DataTypeAssertion::MinimumSize {
            bits: BitCount::new(64),
        },
        SourceClass::DynamicObservation,
    );
    let claims = [declared.clone(), observed.clone()];
    let before = run(&claims, &Policy::default());
    assert_eq!(standing(&before, &declared), ClaimStanding::Overruled);
    assert_eq!(standing(&before, &observed), ClaimStanding::Unranked);
    assert_ne!(before.conflicts(), []);
    let selector = SourceSelector::builder()
        .source(SourceClass::DynamicObservation)
        .target(OverrideTarget::Fact {
            fact: observed.content().fact(),
        })
        .build();
    let disabled = Policy::default()
        .with_source_override(control(selector.clone(), SourceActivation::Disabled));
    let after = run(&claims, &disabled);
    assert_eq!(after.conflicts(), []);
    assert_eq!(standing(&after, &declared), ClaimStanding::Effective);
    assert_eq!(standing(&after, &observed), ClaimStanding::Disabled);
    assert_eq!(
        after.fact(&declared.content().fact()).unwrap().value(),
        run(std::slice::from_ref(&declared), &Policy::default()).facts()[0].value()
    );
    assert_eq!(
        run(
            &claims,
            &disabled.with_source_override(control(selector, SourceActivation::Enabled))
        ),
        before
    );
}

#[test]
fn disabled_binary_evidence_neither_contests_human_pins_nor_contributes_members_or_constraints() {
    let selector = source(SourceClass::BinaryDerivedProof);
    let disabled = Policy::default()
        .with_source_override(control(selector.clone(), SourceActivation::Disabled));
    for stage in [ImageStage::FileImage, ImageStage::RuntimeImage] {
        for (human_value, proof_value) in assertions(stage) {
            let human = Spec::new(0x1000, human_value, SourceClass::HumanDecision)
                .in_stage(stage)
                .build();
            let proof = Spec::new(0x1000, proof_value, SourceClass::BinaryDerivedProof)
                .in_stage(stage)
                .build();
            let claims = [human.clone(), proof.clone()];
            let before = run(&claims, &Policy::default());
            let expected = run(std::slice::from_ref(&human), &Policy::default());
            let after = run(&claims, &disabled);
            assert_eq!(
                after.fact(&human.content().fact()).unwrap().value(),
                expected.facts()[0].value()
            );
            assert_eq!(standing(&after, &human), ClaimStanding::Effective);
            assert_eq!(standing(&after, &proof), ClaimStanding::Disabled);
            assert_eq!(after.conflicts(), []);
            assert_eq!(
                run(
                    &claims,
                    &disabled
                        .clone()
                        .with_source_override(control(selector.clone(), SourceActivation::Enabled))
                ),
                before
            );
        }
    }
}

#[test]
fn disabled_boundaries_stop_contributing_cross_function_overlap_constraints() {
    let first = Spec::new(
        0x1000,
        FactValue::FunctionBoundaries {
            body: crate::common::runtime_body(&[(0x1000, 32)]),
        },
        SourceClass::HumanDecision,
    )
    .build();
    let second = Spec::new(
        0x1010,
        FactValue::FunctionBoundaries {
            body: crate::common::runtime_body(&[(0x1010, 32)]),
        },
        SourceClass::DebugInformation,
    )
    .build();
    let claims = [first.clone(), second.clone()];
    let before = run(&claims, &Policy::default());
    assert_eq!(before.conflicts().len(), 1);
    assert_eq!(
        before.conflicts()[0].category(),
        ConflictCategory::ConstraintViolation
    );
    let selector = SourceSelector::builder()
        .source(SourceClass::DebugInformation)
        .target(OverrideTarget::Kind {
            kind: FactKind::FunctionBoundaries,
        })
        .build();
    let disabled = Policy::default()
        .with_source_override(control(selector.clone(), SourceActivation::Disabled));
    let after = run(&claims, &disabled);
    assert_eq!(after.conflicts(), []);
    assert_eq!(standing(&after, &first), ClaimStanding::Effective);
    assert_eq!(standing(&after, &second), ClaimStanding::Disabled);
    assert_eq!(
        run(
            &claims,
            &disabled.with_source_override(control(selector, SourceActivation::Enabled))
        ),
        before
    );
}
