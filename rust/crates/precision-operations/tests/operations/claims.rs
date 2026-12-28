//! Generic decisions preserve independent components, recorded ownership and durable undo.

use precision_abi::ParameterIndex;
use precision_attribution::TrackingLevel;
use precision_binary_model::{BitCount, InputIdentity};
use precision_claims::{
    ClaimStatus, Combiner, DataTypeAssertion, EffectiveValue, Element, FactKind, FactValue,
    KindPolicy, Policy, PrototypeAssertion, RankEntry, ScalarValue, SourceClass,
};
use precision_journal::JournalError;
use precision_operations::{OperationError, OperationsConfig};
use precision_project::ProjectError;
use precision_types::{FieldIndex, TypeId};

use crate::support::{TestOperations, Workspace, element, human, llm};

fn subject() -> Element {
    Element::Type {
        type_id: TypeId::from_digest([7; 32]),
    }
}

fn size(index: u32, bits: u64) -> FactValue {
    FactValue::DataType {
        assertion: DataTypeAssertion::FieldSize {
            index: FieldIndex::new(index),
            bits: BitCount::new(bits),
        },
    }
}

fn resolved_size(operations: &TestOperations, target: Element) -> Option<u64> {
    operations
        .element_facts(target)
        .unwrap()
        .continue_value()
        .expect("facts completed")
        .into_iter()
        .find_map(|fact| {
            let EffectiveValue::DataType {
                assertion: ScalarValue::Resolved { support },
            } = fact.value()
            else {
                return None;
            };
            let DataTypeAssertion::FieldSize { index, bits } = support.value() else {
                return None;
            };
            (index.get() == 0).then_some(bits.get())
        })
}

#[test]
fn independent_type_decisions_replace_only_the_exact_field_or_parameter() {
    let workspace = Workspace::new();
    let operations = workspace.operations();
    let who = human("cli", "alice");
    let prior = operations
        .decide_fact(subject(), size(0, 8), &who)
        .unwrap()
        .continue_value()
        .expect("fact decision completed");
    let field = operations
        .decide_fact(subject(), size(1, 8), &who)
        .unwrap()
        .continue_value()
        .expect("fact decision completed");
    let parameter = |index, digest| FactValue::DataType {
        assertion: DataTypeAssertion::Prototype {
            assertion: PrototypeAssertion::ParameterType {
                index: ParameterIndex::new(index),
                type_id: TypeId::from_digest([digest; 32]),
            },
        },
    };
    let old_parameter = operations
        .decide_fact(subject(), parameter(0, 1), &who)
        .unwrap()
        .continue_value()
        .expect("fact decision completed");
    let other_parameter = operations
        .decide_fact(subject(), parameter(1, 1), &who)
        .unwrap()
        .continue_value()
        .expect("fact decision completed");
    let replacement = operations
        .decide_fact(subject(), size(0, 16), &who)
        .unwrap()
        .continue_value()
        .expect("fact decision completed");
    operations
        .decide_fact(subject(), parameter(0, 2), &who)
        .unwrap()
        .continue_value()
        .expect("fact decision completed");
    let claims = operations
        .claims(subject())
        .unwrap()
        .continue_value()
        .expect("claims completed");
    assert_eq!(claims.len(), 6);
    for receipt in [prior, old_parameter] {
        assert_eq!(
            claims
                .iter()
                .find(|claim| Some(claim.id()) == receipt.claim())
                .unwrap()
                .status(),
            ClaimStatus::Retracted
        );
    }
    for receipt in [field, other_parameter, replacement] {
        assert_eq!(
            claims
                .iter()
                .find(|claim| Some(claim.id()) == receipt.claim())
                .unwrap()
                .status(),
            ClaimStatus::Active
        );
    }
    assert_eq!(resolved_size(&operations, subject()), Some(16));
    assert_eq!(
        operations
            .element_facts(subject())
            .unwrap()
            .continue_value()
            .expect("facts completed")
            .len(),
        4
    );
    let repeated = operations
        .decide_fact(subject(), size(0, 16), &who)
        .unwrap()
        .continue_value()
        .expect("fact decision completed");
    assert_eq!(repeated.claim(), replacement.claim());
    assert_eq!(
        repeated.sequence(),
        operations.project().journal().last_sequence().unwrap()
    );
    assert_eq!(operations.project().manifest().unwrap().inputs(), []);
}

#[test]
fn owned_retraction_restores_the_retained_llm_value_and_supports_undo_redo_restart() {
    let workspace = Workspace::new();
    let operations = workspace.operations();
    let who = human("cli", "alice");
    operations
        .decide_fact(subject(), size(0, 8), &llm("mcp", "model", "exact-model"))
        .unwrap()
        .continue_value()
        .expect("fact decision completed");
    let pin = operations
        .decide_fact(subject(), size(0, 16), &who)
        .unwrap()
        .continue_value()
        .expect("fact decision completed");
    assert_eq!(resolved_size(&operations, subject()), Some(16));
    let before = operations.project().journal().last_sequence().unwrap();
    assert!(matches!(
        operations.retract_claim(subject(), pin.claim().unwrap(), &human("cli", "bob")),
        Err(OperationError::Project(cause))
            if matches!(*cause, ProjectError::Journal(JournalError::ClaimNotOwned { .. }))
    ));
    assert_eq!(
        operations.project().journal().last_sequence().unwrap(),
        before
    );
    let retract = operations
        .retract_claim(subject(), pin.claim().unwrap(), &who)
        .unwrap()
        .continue_value()
        .expect("retraction completed");
    assert_eq!(resolved_size(&operations, subject()), Some(8));
    assert_eq!(
        operations
            .retract_claim(subject(), pin.claim().unwrap(), &who)
            .unwrap()
            .continue_value()
            .expect("retraction completed"),
        retract
    );
    for _ in 0..3 {
        operations
            .undo(Some(retract.sequence()), &who)
            .unwrap()
            .continue_value()
            .expect("undo completed");
        assert_eq!(resolved_size(&operations, subject()), Some(16));
        operations
            .redo(Some(retract.sequence()), &who)
            .unwrap()
            .continue_value()
            .expect("redo completed");
        assert_eq!(resolved_size(&operations, subject()), Some(8));
        assert!(matches!(
            operations.redo(None, &who),
            Err(OperationError::NothingToRedo)
        ));
    }
    operations.end_session().unwrap();
    drop(operations);
    let operations = workspace.operations();
    assert_eq!(resolved_size(&operations, subject()), Some(8));
    assert_eq!(
        operations
            .claims(subject())
            .unwrap()
            .continue_value()
            .expect("claims completed")
            .len(),
        2
    );
}

#[test]
fn generic_address_validation_and_address_only_annotations_keep_their_boundaries() {
    let workspace = Workspace::new();
    let operations = workspace.operations();
    let who = human("cli", "alice");
    let input = InputIdentity::of_content(b"unregistered image");
    let target = element(input, 0x1000);
    assert!(matches!(operations.decide_fact(target, size(0, 8), &who),
        Err(OperationError::InputNotAnalysed { input: found }) if found == input));
    assert_eq!(
        operations
            .claims(target)
            .unwrap()
            .continue_value()
            .expect("claims completed"),
        []
    );
    assert!(matches!(
        operations.rename_function(subject(), "name", &who),
        Err(OperationError::AddressRequired { .. })
    ));
    assert!(matches!(
        operations.comment_address(subject(), "comment", &who),
        Err(OperationError::AddressRequired { .. })
    ));
    operations
        .project()
        .add_input(input, operations.tracking_level().project(&who))
        .unwrap()
        .continue_value()
        .expect("input registration completed");
    operations
        .decide_fact(target, size(0, 8), &who)
        .unwrap()
        .continue_value()
        .expect("fact decision completed");
    assert_eq!(resolved_size(&operations, target), Some(8));
    assert_eq!(
        operations
            .element_facts(subject())
            .unwrap()
            .continue_value()
            .expect("facts completed"),
        []
    );
}

#[test]
fn observed_integer_decisions_preserve_the_authors_declared_type() {
    let workspace = Workspace::new();
    let operations = workspace.operations();
    let who = human("cli", "alice");
    let declaration = operations
        .decide_fact(
            subject(),
            FactValue::DataType {
                assertion: DataTypeAssertion::Type {
                    type_id: TypeId::from_digest([1; 32]),
                },
            },
            &who,
        )
        .unwrap()
        .continue_value()
        .expect("fact decision completed");
    let observed = operations
        .decide_fact(
            subject(),
            FactValue::DataType {
                assertion: DataTypeAssertion::ObservedInteger {
                    value: precision_types::IntegerValue::from_signed_bytes_be(&[8]),
                },
            },
            &who,
        )
        .unwrap()
        .continue_value()
        .expect("fact decision completed");
    let claims = operations
        .claims(subject())
        .unwrap()
        .continue_value()
        .expect("claims completed");
    assert_eq!(claims.len(), 2);
    assert!(
        claims
            .iter()
            .all(|claim| claim.status() == ClaimStatus::Active)
    );
    for id in [declaration.claim(), observed.claim()] {
        assert!(claims.iter().any(|claim| Some(claim.id()) == id));
    }
    let facts = operations
        .element_facts(subject())
        .unwrap()
        .continue_value()
        .expect("facts completed");
    assert_eq!(facts.len(), 1);
    assert!(matches!(facts[0].value(), EffectiveValue::DataType {
        assertion: ScalarValue::Resolved { support }
    } if support.claims() == [declaration.claim().unwrap()]));
}

#[test]
fn ownership_uses_exactly_the_identity_retained_by_the_tracking_level() {
    for level in [
        TrackingLevel::Complete,
        TrackingLevel::Reduced,
        TrackingLevel::Minimal,
    ] {
        let workspace = Workspace::new();
        let operations =
            workspace.operations_with(OperationsConfig::builder().tracking_level(level).build());
        operations
            .decide_fact(subject(), size(0, 8), &human("cli", "alice"))
            .unwrap()
            .continue_value()
            .expect("fact decision completed");
        operations
            .decide_fact(subject(), size(0, 16), &human("cli", "bob"))
            .unwrap()
            .continue_value()
            .expect("fact decision completed");
        let claims = operations
            .claims(subject())
            .unwrap()
            .continue_value()
            .expect("claims completed");
        assert_eq!(claims.len(), 2);
        assert_eq!(
            claims
                .iter()
                .filter(|claim| claim.status() == ClaimStatus::Active)
                .count(),
            if level == TrackingLevel::Complete {
                2
            } else {
                1
            }
        );
        for claim in &claims {
            assert_eq!(claim.content().attribution().level(), level);
            assert_eq!(claim.content().source(), SourceClass::HumanDecision);
        }
    }
}

#[test]
fn policy_changes_require_human_origin_and_are_attributed_undoable_and_durable() {
    let workspace = Workspace::new();
    let operations = workspace.operations();
    let defaults = Policy::default();
    let policy = Policy::builder()
        .names(
            KindPolicy::builder()
                .combiner(Combiner::PrimaryWithAliases)
                .ranking(vec![RankEntry::any(SourceClass::AnalysisHeuristic)])
                .build(),
        )
        .comments(defaults.base(FactKind::Comment).clone())
        .build()
        .unwrap();
    assert!(matches!(
        operations.set_arbitration_policy(policy.clone(), &llm("mcp", "model", "exact-model")),
        Err(OperationError::PolicyRequiresHuman)
    ));
    assert_eq!(operations.project().manifest().unwrap().policy(), &defaults);
    let who = human("cli", "alice");
    let receipt = operations
        .set_arbitration_policy(policy.clone(), &who)
        .unwrap()
        .continue_value()
        .expect("policy change completed");
    assert_eq!(receipt.claim(), None);
    assert_eq!(operations.project().manifest().unwrap().policy(), &policy);
    let entry = operations
        .project()
        .journal()
        .entry(receipt.sequence())
        .unwrap()
        .unwrap();
    assert_eq!(
        entry.attribution(),
        &operations.tracking_level().project(&who)
    );
    assert_eq!(
        operations
            .set_arbitration_policy(policy.clone(), &who)
            .unwrap()
            .continue_value()
            .expect("policy change completed"),
        receipt
    );
    for _ in 0..3 {
        operations
            .undo(Some(receipt.sequence()), &who)
            .unwrap()
            .continue_value()
            .expect("undo completed");
        assert_eq!(operations.project().manifest().unwrap().policy(), &defaults);
        operations
            .redo(Some(receipt.sequence()), &who)
            .unwrap()
            .continue_value()
            .expect("redo completed");
        assert_eq!(operations.project().manifest().unwrap().policy(), &policy);
        assert!(matches!(
            operations.redo(None, &who),
            Err(OperationError::NothingToRedo)
        ));
    }
    operations.end_session().unwrap();
    drop(operations);
    assert_eq!(
        workspace
            .operations()
            .project()
            .manifest()
            .unwrap()
            .policy(),
        &policy
    );
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "one scenario walked step by step, its order being what it checks"
)]
fn scoped_policy_changes_preserve_component_identity_deciders_and_durable_undo() {
    use precision_claims::{FactComponent, FactKey, OverrideTarget};
    use precision_types::FieldProperty;
    let workspace = Workspace::new();
    let operations = workspace.operations();
    let first = FactKey::builder()
        .element(subject())
        .kind(FactKind::DataType)
        .build()
        .with_component(FactComponent::Field {
            index: FieldIndex::new(0),
            property: FieldProperty::Size,
        });
    let second = FactKey::builder()
        .element(subject())
        .kind(FactKind::DataType)
        .build()
        .with_component(FactComponent::Field {
            index: FieldIndex::new(1),
            property: FieldProperty::Size,
        });
    let alice = human("cli", "alice");
    let bob = human("mcp", "bob");
    operations
        .decide_fact(subject(), size(0, 8), &alice)
        .unwrap()
        .continue_value()
        .expect("fact decision completed");
    operations
        .decide_fact(subject(), size(0, 16), &llm("mcp", "model", "exact-model"))
        .unwrap()
        .continue_value()
        .expect("fact decision completed");
    let ranking = KindPolicy::builder()
        .combiner(Combiner::PickOne)
        .ranking(Vec::new())
        .build();
    let target = OverrideTarget::Fact { fact: first };
    assert!(matches!(
        operations.override_arbitration_policy(
            target,
            ranking.clone(),
            &llm("mcp", "model", "exact-model")
        ),
        Err(OperationError::PolicyRequiresHuman)
    ));
    assert_eq!(operations.arbitration_policy().unwrap(), Policy::default());
    let receipt = operations
        .override_arbitration_policy(target, ranking.clone(), &alice)
        .unwrap()
        .continue_value()
        .expect("policy override completed");
    assert_eq!(
        operations
            .override_arbitration_policy(target, ranking.clone(), &alice)
            .unwrap()
            .continue_value()
            .expect("policy override completed"),
        receipt
    );
    let policy = operations.arbitration_policy().unwrap();
    assert_eq!(policy.for_fact(&first), &ranking);
    assert_eq!(resolved_size(&operations, subject()), Some(8));
    assert_eq!(
        policy.for_fact(&second),
        Policy::default().base(FactKind::DataType)
    );
    operations
        .undo(Some(receipt.sequence()), &alice)
        .unwrap()
        .continue_value()
        .expect("undo completed");
    assert_eq!(operations.arbitration_policy().unwrap(), Policy::default());
    operations
        .redo(Some(receipt.sequence()), &alice)
        .unwrap()
        .continue_value()
        .expect("redo completed");
    operations
        .override_arbitration_policy(OverrideTarget::Fact { fact: second }, ranking.clone(), &bob)
        .unwrap()
        .continue_value()
        .expect("policy override completed");
    let sequence = operations.project().journal().last_sequence().unwrap();
    operations
        .override_arbitration_policy(target, ranking, &alice)
        .unwrap()
        .continue_value()
        .expect("policy override completed");
    assert_eq!(
        operations.project().journal().last_sequence().unwrap(),
        sequence
    );
    let policy = operations.arbitration_policy().unwrap();
    assert_eq!(policy.overrides().len(), 2);
    assert_eq!(
        policy.overrides()[0].decided_by(),
        &operations.tracking_level().project(&alice)
    );
    assert_eq!(
        policy.overrides()[1].decided_by(),
        &operations.tracking_level().project(&bob)
    );
    operations.end_session().unwrap();
    drop(operations);
    assert_eq!(workspace.operations().arbitration_policy().unwrap(), policy);
}

fn human_field_size_selector(index: u32) -> precision_claims::SourceSelector {
    use precision_claims::{FactComponent, FactKey, OverrideTarget, SourceSelector};
    use precision_types::FieldProperty;
    SourceSelector::builder()
        .source(SourceClass::HumanDecision)
        .target(OverrideTarget::Fact {
            fact: FactKey::builder()
                .element(subject())
                .kind(FactKind::DataType)
                .build()
                .with_component(FactComponent::Field {
                    index: FieldIndex::new(index),
                    property: FieldProperty::Size,
                }),
        })
        .build()
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "one scenario walked step by step, its order being what it checks"
)]
fn human_source_controls_preserve_exact_components_original_assertions_and_durable_undo() {
    use precision_claims::{FactComponent, FactKey, SourceActivation};
    use precision_types::FieldProperty;
    for level in [
        TrackingLevel::Complete,
        TrackingLevel::Reduced,
        TrackingLevel::Minimal,
    ] {
        let workspace = Workspace::new();
        let config = OperationsConfig::builder().tracking_level(level).build();
        let operations = workspace.operations_with(config);
        let alice = human("cli", "alice");
        let reviewer = human("mcp", "reviewer");
        let model = llm("mcp", "model", "exact-model");
        operations
            .decide_fact(subject(), size(0, 8), &alice)
            .unwrap()
            .continue_value()
            .expect("fact decision completed");
        operations
            .decide_fact(subject(), size(0, 16), &model)
            .unwrap()
            .continue_value()
            .expect("fact decision completed");
        operations
            .decide_fact(subject(), size(1, 32), &alice)
            .unwrap()
            .continue_value()
            .expect("fact decision completed");
        let before_claims = operations
            .claims(subject())
            .unwrap()
            .continue_value()
            .expect("claims completed");
        let before = operations
            .element_facts(subject())
            .unwrap()
            .continue_value()
            .expect("facts completed");
        let selector = human_field_size_selector(0);
        assert!(matches!(
            operations.set_source_activation(selector.clone(), SourceActivation::Disabled, &model),
            Err(OperationError::PolicyRequiresHuman)
        ));
        assert_eq!(operations.arbitration_policy().unwrap(), Policy::default());
        let receipt = operations
            .set_source_activation(selector.clone(), SourceActivation::Disabled, &reviewer)
            .unwrap()
            .continue_value()
            .expect("source activation completed");
        assert_eq!(receipt.claim(), None);
        assert_eq!(resolved_size(&operations, subject()), Some(16));
        assert_eq!(
            operations
                .claims(subject())
                .unwrap()
                .continue_value()
                .expect("claims completed"),
            before_claims
        );
        let policy = operations.arbitration_policy().unwrap();
        assert_eq!(policy.source_overrides().len(), 1);
        assert_eq!(
            policy.source_overrides()[0].decided_by(),
            &level.project(&reviewer)
        );
        let after = operations
            .element_facts(subject())
            .unwrap()
            .continue_value()
            .expect("facts completed");
        let unrelated = FactKey::builder()
            .element(subject())
            .kind(FactKind::DataType)
            .build()
            .with_component(FactComponent::Field {
                index: FieldIndex::new(1),
                property: FieldProperty::Size,
            });
        assert_eq!(
            after.iter().find(|fact| fact.fact() == unrelated),
            before.iter().find(|fact| fact.fact() == unrelated)
        );
        let sequence = operations.project().journal().last_sequence().unwrap();
        assert_eq!(
            operations
                .set_source_activation(selector.clone(), SourceActivation::Disabled, &reviewer)
                .unwrap()
                .continue_value()
                .expect("source activation completed"),
            receipt
        );
        assert_eq!(
            operations.project().journal().last_sequence().unwrap(),
            sequence
        );
        for _ in 0..3 {
            operations
                .undo(Some(receipt.sequence()), &reviewer)
                .unwrap()
                .continue_value()
                .expect("undo completed");
            assert_eq!(
                operations
                    .element_facts(subject())
                    .unwrap()
                    .continue_value()
                    .expect("facts completed"),
                before
            );
            operations
                .redo(Some(receipt.sequence()), &reviewer)
                .unwrap()
                .continue_value()
                .expect("redo completed");
            assert_eq!(
                operations
                    .element_facts(subject())
                    .unwrap()
                    .continue_value()
                    .expect("facts completed"),
                after
            );
            assert!(matches!(
                operations.redo(None, &reviewer),
                Err(OperationError::NothingToRedo)
            ));
        }
        operations.end_session().unwrap();
        drop(operations);
        let reopened = workspace.operations_with(config);
        assert_eq!(reopened.arbitration_policy().unwrap(), policy);
        assert_eq!(
            reopened
                .claims(subject())
                .unwrap()
                .continue_value()
                .expect("claims completed"),
            before_claims
        );
        assert_eq!(
            reopened
                .element_facts(subject())
                .unwrap()
                .continue_value()
                .expect("facts completed"),
            after
        );
    }
}

#[test]
fn source_activation_checks_human_origin_before_address_admission_without_mutation() {
    use precision_claims::{FactKey, OverrideTarget, SourceActivation, SourceSelector};
    let workspace = Workspace::new();
    let operations = workspace.operations();
    let selector = SourceSelector::builder()
        .source(SourceClass::DebugInformation)
        .target(OverrideTarget::Fact {
            fact: FactKey::builder()
                .element(element(InputIdentity::of_content(b"missing"), 0x1000))
                .kind(FactKind::Name)
                .build(),
        })
        .build();
    let before = operations.project().journal().last_sequence().unwrap();
    assert!(matches!(
        operations.set_source_activation(
            selector.clone(),
            SourceActivation::Disabled,
            &llm("mcp", "model", "exact-model")
        ),
        Err(OperationError::PolicyRequiresHuman)
    ));
    assert!(matches!(
        operations.set_source_activation(
            selector,
            SourceActivation::Disabled,
            &human("cli", "reviewer")
        ),
        Err(OperationError::InputNotAnalysed { .. })
    ));
    assert_eq!(
        operations.project().journal().last_sequence().unwrap(),
        before
    );
    assert_eq!(operations.arbitration_policy().unwrap(), Policy::default());
}
