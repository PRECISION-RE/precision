use crate::claim_fixtures::inputs::{current_input, element, other_input};
use crate::common::{Spec, alias, primary, symbol};
use precision_binary_model::{ImageStage, StageAddress, VirtualAddress};
use precision_claims::{
    Claim, ClaimContent, ClaimDecision, ClaimDecisionError, ClaimError, ClaimId, ClaimStanding,
    ConflictId, ConflictMember, EffectiveValue, FactKey, FactKind, FactValue, ImageAnchor,
    Membership, Policy, PrimaryName, Resolution, ReturnBehavior, ScalarValue, SetAssertion,
    SetExtent, SourceClass, resolve,
};
use std::collections::BTreeSet;

fn run(claims: &[Claim]) -> Resolution {
    resolve(claims, &Policy::default(), &[current_input()])
}
fn decision(claims: &[Claim], member: Option<ConflictMember>) -> ClaimDecision {
    let resolution = run(claims);
    let conflict = resolution
        .conflicts()
        .iter()
        .find(|conflict| conflict.member() == member)
        .unwrap();
    ClaimDecision::builder()
        .conflict(conflict.id())
        .maybe_member(member)
        .predecessors(conflict.claims().to_vec())
        .build()
        .unwrap()
}
fn names() -> Vec<Claim> {
    vec![
        Spec::new(1, primary("first"), SourceClass::HumanDecision)
            .by("alice")
            .build(),
        Spec::new(1, primary("second"), SourceClass::HumanDecision)
            .by("bob")
            .build(),
    ]
}
fn primary_name(resolution: &Resolution) -> &PrimaryName {
    let EffectiveValue::Name { primary, .. } = resolution
        .fact(
            &FactKey::builder()
                .element(element(1))
                .kind(FactKind::Name)
                .build(),
        )
        .unwrap()
        .value()
    else {
        panic!("name fact");
    };
    primary
}
fn selected(resolution: &Resolution, expected: &str) {
    let PrimaryName::Resolved { name } = primary_name(resolution) else {
        panic!("resolved human name");
    };
    assert_eq!(name.name(), &symbol(expected));
}

#[test]
fn explicit_resolution_keeps_original_human_claims_and_does_not_use_arrival_order() {
    let mut claims = names();
    assert!(matches!(
        primary_name(&run(&claims)),
        PrimaryName::Unresolved { .. }
    ));
    let resolved = Spec::new(1, primary("selected"), SourceClass::HumanDecision)
        .by("reviewer")
        .decision(decision(&claims, None))
        .build();
    claims.push(resolved.clone());
    let resolution = run(&claims);
    selected(&resolution, "selected");
    assert_eq!(resolution.conflicts(), []);
    let standings = resolution
        .fact(&resolved.content().fact())
        .unwrap()
        .standings();
    for original in &claims[..2] {
        assert_eq!(standings[&original.id()], ClaimStanding::Overruled);
    }
    assert_eq!(standings[&resolved.id()], ClaimStanding::Effective);
    claims.reverse();
    claims.push(resolved);
    assert_eq!(run(&claims), resolution);
}

#[test]
fn concurrent_resolutions_and_unreviewed_future_humans_stay_tied_until_explicitly_examined() {
    let mut claims = names();
    let examined = decision(&claims, None);
    claims.extend([
        Spec::new(1, primary("left"), SourceClass::HumanDecision)
            .by("left")
            .decision(examined.clone())
            .build(),
        Spec::new(1, primary("right"), SourceClass::HumanDecision)
            .by("right")
            .decision(examined)
            .build(),
    ]);
    assert!(
        matches!(primary_name(&run(&claims)), PrimaryName::Unresolved { candidates } if candidates.len()==2)
    );
    let resolution_claim = Spec::new(1, primary("final"), SourceClass::HumanDecision)
        .by("reviewer")
        .decision(decision(&claims, None))
        .build();
    claims.push(resolution_claim.clone());
    selected(&run(&claims), "final");
    claims.push(
        Spec::new(1, primary("future"), SourceClass::HumanDecision)
            .by("future")
            .build(),
    );
    assert!(
        matches!(primary_name(&run(&claims)), PrimaryName::Unresolved { candidates } if candidates.len()==2)
    );
    claims.pop();
    *claims.last_mut().unwrap() = resolution_claim.retracted();
    assert!(
        matches!(primary_name(&run(&claims)), PrimaryName::Unresolved { candidates } if candidates.len()==2)
    );
}

#[test]
fn inactive_and_retracted_decisions_restore_original_contenders_and_scope_isolation() {
    let mut claims = names();
    let examined = decision(&claims, None);
    let resolved = Spec::new(1, primary("selected"), SourceClass::HumanDecision)
        .by("reviewer")
        .decision(examined.clone())
        .build();
    for disabled in [
        resolved.clone().retracted(),
        Spec::new(1, primary("selected"), SourceClass::HumanDecision)
            .by("reviewer")
            .decision(examined.clone())
            .anchor(
                ImageAnchor::builder()
                    .input(other_input())
                    .stage(ImageStage::RuntimeImage)
                    .build(),
            )
            .build(),
    ] {
        let mut disabled_claims = claims.clone();
        disabled_claims.push(disabled);
        assert!(matches!(
            primary_name(&run(&disabled_claims)),
            PrimaryName::Unresolved { .. }
        ));
    }
    claims.push(
        Spec::new(2, primary("unrelated"), SourceClass::HumanDecision)
            .decision(examined)
            .build(),
    );
    assert!(matches!(
        primary_name(&run(&claims)),
        PrimaryName::Unresolved { .. }
    ));
    claims.push(resolved);
    selected(&run(&claims), "selected");
}

#[test]
fn keeping_both_names_as_aliases_resolves_the_examined_primary_contest() {
    let mut claims = names();
    let examined = decision(&claims, None);
    for name in ["first", "second"] {
        claims.push(
            Spec::new(1, alias(name), SourceClass::HumanDecision)
                .by("reviewer")
                .decision(examined.clone())
                .build(),
        );
    }
    let resolution = run(&claims);
    assert_eq!(primary_name(&resolution), &PrimaryName::Absent);
    assert_eq!(resolution.conflicts(), []);
    let EffectiveValue::Name { aliases, .. } = resolution
        .fact(&claims[0].content().fact())
        .unwrap()
        .value()
    else {
        panic!("names");
    };
    assert_eq!(
        aliases
            .iter()
            .map(|support| support.name().as_str())
            .collect::<Vec<_>>(),
        ["first", "second"]
    );
}

#[test]
fn shared_scalar_selection_resolves_return_decisions_and_restores_them_on_retraction() {
    let mut claims: Vec<_> = [ReturnBehavior::Returns, ReturnBehavior::DoesNotReturn]
        .into_iter()
        .map(|behavior| {
            Spec::new(
                1,
                FactValue::NoReturn { behavior },
                SourceClass::HumanDecision,
            )
            .build()
        })
        .collect();
    let resolved = Spec::new(
        1,
        FactValue::NoReturn {
            behavior: ReturnBehavior::Returns,
        },
        SourceClass::HumanDecision,
    )
    .by("reviewer")
    .decision(decision(&claims, None))
    .build();
    claims.push(resolved.clone());
    let resolution = run(&claims);
    assert_eq!(resolution.conflicts(), []);
    let EffectiveValue::NoReturn {
        behavior: ScalarValue::Resolved { support },
    } = resolution.fact(&resolved.content().fact()).unwrap().value()
    else {
        panic!("resolved return");
    };
    assert_eq!(support.value(), &ReturnBehavior::Returns);
    *claims.last_mut().unwrap() = resolved.retracted();
    assert_eq!(run(&claims).conflicts().len(), 1);
}

fn address(value: u64) -> StageAddress {
    StageAddress::RuntimeImage(VirtualAddress::new(value))
}
fn targets(members: &[u64], switch: bool) -> FactValue {
    let targets = SetAssertion::builder()
        .members(
            members
                .iter()
                .copied()
                .map(address)
                .collect::<BTreeSet<_>>(),
        )
        .extent(SetExtent::Closed)
        .build();
    if switch {
        FactValue::SwitchTargets { targets }
    } else {
        FactValue::CallTargets { targets }
    }
}

#[test]
fn member_resolutions_do_not_erase_other_targets_or_certify_an_entire_closed_set() {
    for switch in [false, true] {
        let mut claims = vec![
            Spec::new(1, targets(&[7, 8], switch), SourceClass::HumanDecision)
                .by("alice")
                .build(),
            Spec::new(1, targets(&[8, 9], switch), SourceClass::HumanDecision)
                .by("bob")
                .build(),
        ];
        let member = if switch {
            ConflictMember::SwitchTarget { target: address(7) }
        } else {
            ConflictMember::CallTarget { target: address(7) }
        };
        let resolved = Spec::new(1, targets(&[], switch), SourceClass::HumanDecision)
            .by("reviewer")
            .decision(decision(&claims, Some(member)))
            .build();
        claims.push(resolved.clone());
        let resolution = run(&claims);
        assert_eq!(resolution.conflicts().len(), 1);
        assert_eq!(
            resolution.conflicts()[0].member().unwrap().address(),
            address(9)
        );
        let (EffectiveValue::CallTargets { targets: values }
        | EffectiveValue::SwitchTargets { targets: values }) =
            resolution.fact(&resolved.content().fact()).unwrap().value()
        else {
            panic!("target membership");
        };
        assert_eq!(values.closed_by(), []);
        let states: Vec<_> = values
            .entries()
            .iter()
            .map(|entry| match entry.membership() {
                ScalarValue::Resolved { support } => Some(*support.value()),
                _ => None,
            })
            .collect();
        assert_eq!(
            states,
            [Some(Membership::Excluded), Some(Membership::Included), None]
        );
        assert_eq!(
            resolution
                .fact(&resolved.content().fact())
                .unwrap()
                .standings()[&claims[0].id()],
            ClaimStanding::PartiallyEffective
        );
        *claims.last_mut().unwrap() = resolved.retracted();
        assert_eq!(run(&claims).conflicts().len(), 2);
    }
}

#[test]
fn canonical_metadata_preserves_ordinary_claims_and_fingerprints_every_decision_field() {
    let ordinary = names().remove(0);
    let examined = decision(&names(), None);
    let before = serde_json::to_value(&ordinary).unwrap();
    assert!(before["content"].get("decision").is_none());
    let content = ordinary.content();
    let build = |decision| {
        ClaimContent::builder()
            .bounds(&precision_resource_bounds::ResourceBounds::default())
            .element(content.element())
            .value(content.value().clone())
            .source(content.source())
            .producer(content.producer().clone())
            .attribution(content.attribution().clone())
            .evidence(content.evidence())
            .maybe_decision(decision)
            .build()
            .unwrap()
    };
    assert_eq!(build(None), *content);
    assert_eq!(build(None).id(), content.id());
    let resolved = build(Some(examined.clone()));
    assert_ne!(resolved.id(), content.id());
    assert_eq!(
        serde_json::from_value::<ClaimContent>(serde_json::to_value(&resolved).unwrap()).unwrap(),
        resolved
    );
    let reversed = ClaimDecision::builder()
        .conflict(examined.conflict())
        .predecessors(
            examined
                .predecessors()
                .iter()
                .rev()
                .copied()
                .chain(examined.predecessors().iter().copied())
                .collect(),
        )
        .build()
        .unwrap();
    assert_eq!(build(Some(reversed)).id(), resolved.id());
    let different = ClaimDecision::builder()
        .conflict("22".repeat(32).parse::<ConflictId>().unwrap())
        .predecessors(examined.predecessors().to_vec())
        .build()
        .unwrap();
    assert_ne!(build(Some(different)).id(), resolved.id());
    let different = ClaimDecision::builder()
        .conflict(examined.conflict())
        .predecessors(vec![ClaimId::from_digest([9; 32])])
        .build()
        .unwrap();
    assert_ne!(build(Some(different)).id(), resolved.id());
}

#[test]
fn automatic_sources_and_unrelated_member_or_constraint_values_cannot_claim_human_precedence() {
    let examined = decision(&names(), None);
    for source in SourceClass::ALL {
        if source != SourceClass::HumanDecision {
            assert_eq!(
                examined.validate_for(&primary("chosen"), source),
                Err(ClaimDecisionError::RequiresHuman { found: source })
            );
        }
    }
    let member = ConflictMember::CallTarget { target: address(7) };
    let scoped = ClaimDecision::builder()
        .conflict(examined.conflict())
        .member(member)
        .predecessors(examined.predecessors().to_vec())
        .build()
        .unwrap();
    assert_eq!(
        scoped.validate_for(&primary("chosen"), SourceClass::HumanDecision),
        Err(ClaimDecisionError::MemberKindMismatch {
            kind: FactKind::Name,
            member
        })
    );
    let open = FactValue::CallTargets {
        targets: SetAssertion::builder()
            .members(BTreeSet::from([address(8)]))
            .extent(SetExtent::Open)
            .build(),
    };
    assert_eq!(
        scoped.validate_for(&open, SourceClass::HumanDecision),
        Err(ClaimDecisionError::MemberNotAsserted { member })
    );
    let original = &names()[0];
    let content = original.content();
    let rejected = ClaimContent::builder()
        .bounds(&precision_resource_bounds::ResourceBounds::default())
        .element(content.element())
        .value(content.value().clone())
        .source(SourceClass::LlmDecision)
        .producer(content.producer().clone())
        .attribution(content.attribution().clone())
        .evidence(content.evidence())
        .decision(examined)
        .build()
        .unwrap_err();
    assert!(matches!(
        rejected,
        ClaimError::Decision(ClaimDecisionError::RequiresHuman {
            found: SourceClass::LlmDecision
        })
    ));
    assert!(std::error::Error::source(&rejected).is_some());
}

#[test]
fn scoped_reference_resolution_keeps_other_relation_kinds_at_the_same_destination() {
    use precision_claims::{CrossReference, CrossReferenceKind, ReferenceAssertion};
    let call = CrossReference::builder()
        .target(address(7))
        .kind(CrossReferenceKind::Call)
        .build();
    let jump = CrossReference::builder()
        .target(address(7))
        .kind(CrossReferenceKind::Jump)
        .build();
    let value = |reference, membership| FactValue::CrossReferences {
        assertion: ReferenceAssertion::builder()
            .reference(reference)
            .membership(membership)
            .build(),
    };
    let mut claims = vec![
        Spec::new(
            1,
            value(call, Membership::Included),
            SourceClass::HumanDecision,
        )
        .by("alice")
        .build(),
        Spec::new(
            1,
            value(call, Membership::Excluded),
            SourceClass::HumanDecision,
        )
        .by("bob")
        .build(),
        Spec::new(
            1,
            value(jump, Membership::Included),
            SourceClass::HumanDecision,
        )
        .by("alice")
        .build(),
    ];
    let member = ConflictMember::CrossReference { reference: call };
    let resolved = Spec::new(
        1,
        value(call, Membership::Excluded),
        SourceClass::HumanDecision,
    )
    .by("reviewer")
    .decision(decision(&claims, Some(member)))
    .build();
    claims.push(resolved.clone());
    let resolution = run(&claims);
    assert_eq!(resolution.conflicts(), []);
    let EffectiveValue::CrossReferences { references } =
        resolution.fact(&resolved.content().fact()).unwrap().value()
    else {
        panic!("references");
    };
    for entry in references.entries() {
        let ScalarValue::Resolved { support } = entry.membership() else {
            panic!("resolved edge");
        };
        let expected = if *entry.member() == call {
            Membership::Excluded
        } else {
            Membership::Included
        };
        assert_eq!(support.value(), &expected);
    }
    assert_eq!(references.entries().len(), 2);
    claims.reverse();
    assert_eq!(run(&claims), resolution);
}

#[test]
fn component_resolutions_keep_other_fields_and_real_layout_constraints() {
    use precision_binary_model::BitCount;
    use precision_claims::{ConstraintViolation, DataTypeAssertion};
    use precision_types::FieldIndex;
    let index = FieldIndex::new(0);
    let value = |bits| FactValue::DataType {
        assertion: DataTypeAssertion::FieldSize {
            index,
            bits: BitCount::new(bits),
        },
    };
    let mut claims = vec![
        Spec::new(1, value(8), SourceClass::HumanDecision)
            .by("alice")
            .build(),
        Spec::new(1, value(16), SourceClass::HumanDecision)
            .by("bob")
            .build(),
        Spec::new(
            1,
            FactValue::DataType {
                assertion: DataTypeAssertion::Size {
                    bits: BitCount::new(8),
                },
            },
            SourceClass::HumanDecision,
        )
        .build(),
        Spec::new(
            1,
            FactValue::DataType {
                assertion: DataTypeAssertion::FieldOffset {
                    index,
                    bits: BitCount::new(0),
                },
            },
            SourceClass::HumanDecision,
        )
        .build(),
        Spec::new(
            1,
            FactValue::DataType {
                assertion: DataTypeAssertion::FieldSize {
                    index: FieldIndex::new(1),
                    bits: BitCount::new(32),
                },
            },
            SourceClass::HumanDecision,
        )
        .build(),
    ];
    let resolved = Spec::new(1, value(16), SourceClass::HumanDecision)
        .by("reviewer")
        .decision(decision(&claims, None))
        .build();
    claims.push(resolved.clone());
    let resolution = run(&claims);
    let EffectiveValue::DataType {
        assertion: ScalarValue::Resolved { support },
    } = resolution.fact(&resolved.content().fact()).unwrap().value()
    else {
        panic!("resolved field");
    };
    assert_eq!(
        support.value(),
        &DataTypeAssertion::FieldSize {
            index,
            bits: BitCount::new(16)
        }
    );
    assert!(resolution.conflicts().iter().any(|conflict| matches!(
        conflict.constraint(),
        Some(ConstraintViolation::DataLayout { .. })
    )));
    assert_eq!(
        resolution
            .fact(&claims[4].content().fact())
            .unwrap()
            .standings()[&claims[4].id()],
        ClaimStanding::Effective
    );
}

#[test]
fn constraint_only_resolution_values_and_cross_stage_scopes_are_rejected() {
    use precision_binary_model::{BitCount, FileOffset};
    use precision_claims::DataTypeAssertion;
    let examined = decision(&names(), None);
    let constraint = FactValue::DataType {
        assertion: DataTypeAssertion::MinimumSize {
            bits: BitCount::new(8),
        },
    };
    assert_eq!(
        examined.validate_for(&constraint, SourceClass::HumanDecision),
        Err(ClaimDecisionError::NonDecisionValue {
            kind: FactKind::DataType
        })
    );
    let member = ConflictMember::CallTarget {
        target: StageAddress::FileImage(FileOffset::new(7)),
    };
    let scoped = ClaimDecision::builder()
        .conflict(examined.conflict())
        .member(member)
        .predecessors(examined.predecessors().to_vec())
        .build()
        .unwrap();
    let original = &names()[0];
    let content = original.content();
    let rejected = ClaimContent::builder()
        .bounds(&precision_resource_bounds::ResourceBounds::default())
        .element(content.element())
        .value(targets(&[], false))
        .source(SourceClass::HumanDecision)
        .producer(content.producer().clone())
        .attribution(content.attribution().clone())
        .evidence(content.evidence())
        .decision(scoped)
        .build()
        .unwrap_err();
    assert_eq!(
        rejected,
        ClaimError::DecisionMemberStageMismatch {
            element: address(1),
            member
        }
    );
}

#[test]
fn digest_includes_exact_member_scope_without_changing_the_asserted_value() {
    let original = Spec::new(1, targets(&[7, 8], false), SourceClass::HumanDecision).build();
    let content = original.content();
    let predecessor = ClaimId::from_digest([9; 32]);
    let build = |target| {
        let decision = ClaimDecision::builder()
            .conflict("11".repeat(32).parse().unwrap())
            .member(ConflictMember::CallTarget { target })
            .predecessors(vec![predecessor])
            .build()
            .unwrap();
        ClaimContent::builder()
            .bounds(&precision_resource_bounds::ResourceBounds::default())
            .element(content.element())
            .value(content.value().clone())
            .source(content.source())
            .producer(content.producer().clone())
            .attribution(content.attribution().clone())
            .evidence(content.evidence())
            .decision(decision)
            .build()
            .unwrap()
    };
    let first = build(address(7));
    let second = build(address(8));
    assert_eq!(first.value(), second.value());
    assert_ne!(first.id(), second.id());
}
