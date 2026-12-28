//! Source byte identity and image stage gate every address-bound claim before ranking.
use crate::claim_fixtures::inputs::{current_input, other_input};
use crate::common::{Spec, primary};
use crate::fact_fixtures::assertions;
use precision_binary_model::ImageStage;
use precision_claims::{ClaimStanding, FactKind, ImageAnchor, Policy, SourceClass, resolve};

fn anchor(stage: ImageStage, other_bytes: bool) -> ImageAnchor {
    ImageAnchor::builder()
        .input(if other_bytes {
            other_input()
        } else {
            current_input()
        })
        .stage(stage)
        .build()
}

#[test]
fn independent_types_are_applicable_without_inputs_but_reject_address_only_assertions() {
    use precision_claims::{Claim, ClaimContent, ClaimError, Element};
    let type_id = precision_types::TypeId::from_digest([1; 32]);
    let element = Element::Type { type_id };
    for (value, _) in assertions(ImageStage::RuntimeImage) {
        let original = Spec::new(0x1000, value.clone(), SourceClass::HumanDecision).build();
        let content = original.content();
        let result = ClaimContent::builder()
            .bounds(&precision_resource_bounds::ResourceBounds::default())
            .element(element)
            .value(value.clone())
            .source(content.source())
            .producer(content.producer().clone())
            .attribution(content.attribution().clone())
            .evidence(content.evidence())
            .build();
        match value.kind() {
            FactKind::FunctionBoundaries
            | FactKind::Prototype
            | FactKind::NoReturn
            | FactKind::CallTargets
            | FactKind::CrossReferences
            | FactKind::SwitchLayout
            | FactKind::SwitchTargets => {
                assert!(value.kind().requires_address());
                assert_eq!(
                    result,
                    Err(ClaimError::AddressRequired {
                        kind: value.kind(),
                        type_id
                    })
                );
            }
            FactKind::Name
            | FactKind::Comment
            | FactKind::CallingConvention
            | FactKind::DataType => {
                assert!(!value.kind().requires_address());
                let claim = Claim::new(result.unwrap());
                assert_eq!(claim.content().anchor(), None);
                let resolution = resolve(std::slice::from_ref(&claim), &Policy::default(), &[]);
                assert_eq!(
                    resolution
                        .fact(&claim.content().fact())
                        .unwrap()
                        .standings()[&claim.id()],
                    ClaimStanding::Effective
                );
            }
        }
    }
}

#[test]
fn independent_debug_definitions_keep_unanchored_evidence_from_an_unloaded_source_image() {
    use precision_claims::{
        Claim, ClaimContent, Combiner, Element, EvidenceClass, KindPolicy, RankEntry,
    };
    let element = Element::Type {
        type_id: precision_types::TypeId::from_digest([1; 32]),
    };
    let original = Spec::new(0x1000, primary("Node"), SourceClass::DebugInformation).build();
    let content = original.content();
    let source = anchor(ImageStage::RuntimeImage, true);
    let claim = Claim::new(
        ClaimContent::builder()
            .bounds(&precision_resource_bounds::ResourceBounds::default())
            .element(element)
            .value(content.value().clone())
            .source(content.source())
            .producer(content.producer().clone())
            .attribution(content.attribution().clone())
            .evidence(EvidenceClass::Exact)
            .anchor(source)
            .build()
            .unwrap(),
    );
    let policy = Policy::builder()
        .comments(Policy::default().base(FactKind::Comment).clone())
        .names(
            KindPolicy::builder()
                .combiner(Combiner::PrimaryWithAliases)
                .ranking(vec![
                    RankEntry::only()
                        .source(SourceClass::DebugInformation)
                        .evidence(EvidenceClass::Unanchored)
                        .build(),
                ])
                .build(),
        )
        .build()
        .unwrap();
    let resolution = resolve(std::slice::from_ref(&claim), &policy, &[]);
    assert_eq!(
        resolution
            .fact(&claim.content().fact())
            .unwrap()
            .standings()[&claim.id()],
        ClaimStanding::Effective
    );
    assert_eq!(claim.content().anchor(), Some(source));
    assert_eq!(claim.content().evidence(), EvidenceClass::Exact);
    let matched = resolve(std::slice::from_ref(&claim), &policy, &[other_input()]);
    assert_eq!(
        matched.fact(&claim.content().fact()).unwrap().standings()[&claim.id()],
        ClaimStanding::Unranked
    );
    let retracted = claim.retracted();
    let retired = resolve(std::slice::from_ref(&retracted), &policy, &[]);
    assert_eq!(
        retired
            .fact(&retracted.content().fact())
            .unwrap()
            .standings()[&retracted.id()],
        ClaimStanding::Retracted
    );
}

#[test]
fn another_build_or_stage_never_influences_any_kind_even_when_both_inputs_are_loaded() {
    for target_stage in [ImageStage::FileImage, ImageStage::RuntimeImage] {
        let other_stage = match target_stage {
            ImageStage::FileImage => ImageStage::RuntimeImage,
            ImageStage::RuntimeImage => ImageStage::FileImage,
        };
        let values = assertions(target_stage);
        assert_eq!(values.len(), FactKind::ALL.len());
        for (valid_value, foreign_value) in values {
            let source = match valid_value.kind() {
                FactKind::DataType | FactKind::Prototype => SourceClass::DebugInformation,
                _ => SourceClass::BinaryDerivedProof,
            };
            let valid = Spec::new(0x1000, valid_value, source)
                .in_stage(target_stage)
                .build();
            let expected = resolve(
                std::slice::from_ref(&valid),
                &Policy::default(),
                &[current_input()],
            );
            for source in SourceClass::ALL {
                for source_anchor in [
                    anchor(target_stage, true),
                    anchor(other_stage, false),
                    anchor(other_stage, true),
                ] {
                    let foreign = Spec::new(0x1000, foreign_value.clone(), source)
                        .in_stage(target_stage)
                        .anchor(source_anchor)
                        .build();
                    let resolution = resolve(
                        &[foreign.clone(), valid.clone()],
                        &Policy::default(),
                        &[current_input(), other_input()],
                    );
                    let fact = resolution.fact(&valid.content().fact()).unwrap();
                    assert_eq!(
                        fact.value(),
                        expected.facts()[0].value(),
                        "{source:?} {source_anchor:?}"
                    );
                    assert_eq!(
                        fact.standings().get(&valid.id()),
                        Some(&ClaimStanding::Effective)
                    );
                    assert_eq!(
                        fact.standings().get(&foreign.id()),
                        Some(&ClaimStanding::Inapplicable)
                    );
                    assert_eq!(resolution.conflicts(), []);
                }
            }
        }
    }
}

#[test]
fn matching_explicit_anchors_keep_the_implicit_representation_and_identity_for_every_kind() {
    for stage in [ImageStage::FileImage, ImageStage::RuntimeImage] {
        for (value, _) in assertions(stage) {
            let spec = Spec::new(0x1000, value, SourceClass::HumanDecision).in_stage(stage);
            let implicit = spec.build();
            let explicit = spec.anchor(anchor(stage, false)).build();
            assert_eq!(explicit, implicit);
            assert_eq!(explicit.content().anchor(), Some(anchor(stage, false)));
            assert_eq!(
                serde_json::to_vec(&explicit).unwrap(),
                serde_json::to_vec(&implicit).unwrap()
            );
            let resolution = resolve(
                std::slice::from_ref(&explicit),
                &Policy::default(),
                &[current_input()],
            );
            assert_eq!(
                resolution.facts()[0].standings().get(&explicit.id()),
                Some(&ClaimStanding::Effective)
            );
        }
    }
}

#[test]
fn retraction_takes_precedence_over_a_failed_image_anchor() {
    let claim = Spec::new(0x1000, primary("foreign"), SourceClass::HumanDecision)
        .anchor(anchor(ImageStage::RuntimeImage, true))
        .retracted()
        .build();
    let resolution = resolve(
        std::slice::from_ref(&claim),
        &Policy::default(),
        &[current_input(), other_input()],
    );
    assert_eq!(
        resolution.facts()[0].standings().get(&claim.id()),
        Some(&ClaimStanding::Retracted)
    );
    assert_eq!(resolution.conflicts(), []);
}

#[test]
fn a_matching_source_anchor_does_not_make_an_unanalysed_target_applicable() {
    let claim = Spec::new(0x1000, primary("foreign"), SourceClass::HumanDecision)
        .anchor(anchor(ImageStage::RuntimeImage, false))
        .build();
    let resolution = resolve(
        std::slice::from_ref(&claim),
        &Policy::default(),
        &[other_input()],
    );
    assert_eq!(
        resolution.facts()[0].standings().get(&claim.id()),
        Some(&ClaimStanding::Inapplicable)
    );
}
