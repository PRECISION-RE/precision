use precision_attribution::{ClientName, MinimalAttribution, TrackedAttribution};
use precision_binary_model::{FileOffset, StageAddress};
use precision_claims::{
    ClaimId, Combiner, EffectiveValue, EvidenceClass, FactKind, KindPolicy, Membership,
    NameSupport, OverrideTarget, Policy, PolicyOverride, PrimaryName, RankEntry, ReturnBehavior,
    ScalarValue, SetMember, SetValue, SourceActivation, SourceActivationOverride, SourceClass,
    SourceSelector, SymbolName, ValueSupport,
};
use precision_project_format::{EmissionMode, encode_identity, encode_record, encode_scoped};

/// A pass under `bounds` whose clock does not move.
fn observation_pass(
    bounds: &precision_resource_bounds::ResourceBounds,
) -> (
    precision_resource_bounds::ResourceRunOwner,
    precision_pass_host::PassContext,
) {
    use precision_pass_host::{Deadline, PassBudget, PassContext};
    use precision_resource_bounds::{BoundRole, ResourceBound, ResourceRunOwner};

    let mut declarations = PassBudget::resource_declarations();
    declarations.declare(ResourceBound::PassTimeBudget, BoundRole::Attestation);
    let owner = ResourceRunOwner::builder()
        .bounds(bounds)
        .declarations(&declarations)
        .build();
    let context = PassContext::builder()
        .resources(owner.resources())
        .deadline(Deadline::starting_with(
            std::sync::Arc::new(precision_clock::ManualClock::new()),
            bounds.pass_time_budget(),
        ))
        .build();
    (owner, context)
}

/// A manifest that holds the inputs of `candidate` and selects its analysis.
fn manifest_selecting(
    candidate: &crate::DerivedNamespace,
) -> precision_project_format::ProjectManifest {
    let inputs: std::collections::BTreeSet<_> = candidate
        .claims
        .iter()
        .filter_map(|claim| claim.content().element().input())
        .collect();
    precision_project_format::ProjectManifest::builder()
        .inputs(inputs.into_iter().collect::<Vec<_>>())
        .selected_analysis(super::support::selection_of(
            [&candidate.recipe],
            "witness-parity",
        ))
        .build()
}

#[test]
fn checked_observations_match_owned_witnesses_for_every_selector() {
    use crate::derived::DerivedCatalog;
    use crate::derived::observations::{observe, observe_checked};
    use precision_binary_model::{InputIdentity, VirtualAddress};
    use precision_claims::{NamespaceId, ReadSelector, resolve};
    use precision_resource_bounds::{ResourceBounds, ScopedMemory};

    let (_owner, context) = observation_pass(&ResourceBounds::default());
    let memory = ScopedMemory::new(&context);
    let candidate = crate::derived::storage::all_kinds_candidate();
    let manifest = manifest_selecting(&candidate);
    let resolution = resolve(&candidate.claims, manifest.policy(), manifest.inputs());
    assert_ne!(resolution.facts().len(), 0);
    let scoped_resolution = precision_claims::ScopedResolvedFacts::collect(
        &candidate.claims,
        manifest.policy(),
        manifest.inputs(),
        &memory,
        &mut || context.checkpoint(),
    )
    .unwrap();
    let retained = memory.retained_bytes();
    let identity = InputIdentity::of_content(b"observation-input");
    let catalog = DerivedCatalog::builder()
        .incarnation(identity)
        .revision(crate::Sequence::new(0))
        .namespaces(std::collections::BTreeMap::new())
        .build();
    let fact = resolution.facts()[0].fact();
    let selectors = [
        ReadSelector::Fact { fact },
        ReadSelector::Enumeration {
            input: None,
            stage: None,
            kind: fact.kind(),
        },
        ReadSelector::Unmapped {
            input: identity,
            address: VirtualAddress::new(64),
            mapping: identity,
            kind: FactKind::NoReturn,
        },
        ReadSelector::Upstream {
            namespace: NamespaceId::new(identity),
        },
        ReadSelector::Selection,
        ReadSelector::Policy,
    ];
    for selector in selectors {
        let expected = observe(&selector, &manifest, &resolution, &catalog).unwrap();
        let std::ops::ControlFlow::Continue(actual) =
            observe_checked(&selector, &manifest, &scoped_resolution, &catalog, &memory).unwrap()
        else {
            panic!("observation stopped")
        };
        assert_eq!(actual, expected);
        assert_eq!(memory.retained_bytes(), retained);
    }
    let (_low_owner, low_context) =
        observation_pass(&ResourceBounds::builder().pass_memory_bytes(0).build());
    let low_memory = ScopedMemory::new(&low_context);
    let refusal = observe_checked(
        &ReadSelector::Fact { fact },
        &manifest,
        &scoped_resolution,
        &catalog,
        &low_memory,
    );
    assert!(matches!(
        refusal,
        Err(crate::JournalError::Derived(crate::DerivedError::Bound(
            precision_resource_bounds::ResourceBoundError::LimitReached {
                bound: precision_resource_bounds::ResourceBound::PassMemory,
                limit: 0,
                attempted,
            }
        ))) if attempted > 0
    ));
    assert_eq!(low_memory.retained_bytes(), 0);
}

#[test]
fn effective_value_scoped_encoding_matches_owned_encoding() {
    let support = |value| {
        ValueSupport::builder()
            .value(value)
            .claims(vec![ClaimId::from_digest([1; 32])])
            .build()
    };
    let values = vec![
        EffectiveValue::DataType {
            assertion: ScalarValue::Absent,
        },
        EffectiveValue::Prototype {
            assertion: ScalarValue::Absent,
        },
        EffectiveValue::CallingConvention {
            assertion: ScalarValue::Absent,
            common_storage: None,
        },
        EffectiveValue::SwitchLayout {
            layout: ScalarValue::Absent,
        },
        EffectiveValue::SwitchTargets {
            targets: SetValue::builder()
                .entries(vec![])
                .closed_by(vec![])
                .build(),
        },
        EffectiveValue::CrossReferences {
            references: SetValue::builder()
                .entries(vec![])
                .closed_by(vec![])
                .build(),
        },
        EffectiveValue::CallTargets {
            targets: SetValue::builder()
                .entries(vec![
                    SetMember::builder()
                        .member(StageAddress::FileImage(FileOffset::new(64)))
                        .membership(ScalarValue::Resolved {
                            support: ValueSupport::builder()
                                .value(Membership::Included)
                                .claims(vec![ClaimId::from_digest([2; 32])])
                                .build(),
                        })
                        .build(),
                ])
                .closed_by(vec![ClaimId::from_digest([3; 32])])
                .build(),
        },
        EffectiveValue::FunctionBoundaries {
            body: ScalarValue::Absent,
        },
        EffectiveValue::NoReturn {
            behavior: ScalarValue::Resolved {
                support: support(ReturnBehavior::Returns),
            },
        },
        EffectiveValue::NoReturn {
            behavior: ScalarValue::Unresolved {
                candidates: vec![
                    support(ReturnBehavior::Returns),
                    support(ReturnBehavior::DoesNotReturn),
                ],
            },
        },
        EffectiveValue::Name {
            primary: PrimaryName::Resolved {
                name: NameSupport::builder()
                    .name(SymbolName::new("primary").unwrap())
                    .claims(vec![ClaimId::from_digest([4; 32])])
                    .build(),
            },
            aliases: vec![],
        },
        EffectiveValue::Comments { groups: vec![] },
    ];
    for value in values {
        assert_eq!(
            encode_scoped(&value, EmissionMode::Identity).unwrap(),
            encode_identity(&value).unwrap()
        );
        assert_eq!(
            encode_scoped(&value, EmissionMode::Record).unwrap(),
            encode_record(&value).unwrap()
        );
    }
}

#[test]
fn policy_components_match_owned_identity_and_record_encoding() {
    fn compare<T: serde::Serialize + precision_wire_model::WireValue>(value: &T) {
        assert_eq!(
            encode_scoped(value, EmissionMode::Identity).unwrap(),
            encode_identity(value).unwrap()
        );
        assert_eq!(
            encode_scoped(value, EmissionMode::Record).unwrap(),
            encode_record(value).unwrap()
        );
    }

    let policy = KindPolicy::builder()
        .combiner(Combiner::PickOne)
        .ranking(vec![
            RankEntry::any(SourceClass::HumanDecision),
            RankEntry::only()
                .source(SourceClass::DebugInformation)
                .evidence(EvidenceClass::Exact)
                .build(),
        ])
        .build();
    let target = OverrideTarget::Kind {
        kind: FactKind::DataType,
    };
    let attribution = TrackedAttribution::Minimal(MinimalAttribution::new(
        ClientName::new("policy-wire-test").unwrap(),
    ));
    let policy_override = PolicyOverride::builder()
        .target(target)
        .policy(policy.clone())
        .decided_by(attribution.clone())
        .build();
    let selector = SourceSelector::builder()
        .source(SourceClass::DebugInformation)
        .target(target)
        .build();
    let activation = SourceActivationOverride::builder()
        .selector(selector.clone())
        .activation(SourceActivation::Disabled)
        .decided_by(attribution)
        .build();
    compare(&policy);
    compare(&target);
    compare(&policy_override);
    compare(&selector);
    compare(&activation);
    let default = Policy::default();
    compare(&default);
    let changed = |kind| {
        KindPolicy::builder()
            .combiner(default.base(kind).combiner())
            .ranking(vec![])
            .build()
    };
    let complete = Policy::builder()
        .names(default.base(FactKind::Name).clone())
        .comments(default.base(FactKind::Comment).clone())
        .no_return(changed(FactKind::NoReturn))
        .function_boundaries(changed(FactKind::FunctionBoundaries))
        .call_targets(changed(FactKind::CallTargets))
        .cross_references(changed(FactKind::CrossReferences))
        .switch_layout(changed(FactKind::SwitchLayout))
        .switch_targets(changed(FactKind::SwitchTargets))
        .calling_convention(changed(FactKind::CallingConvention))
        .data_type(changed(FactKind::DataType))
        .prototype(changed(FactKind::Prototype))
        .overrides(vec![policy_override])
        .source_overrides(vec![activation])
        .build()
        .unwrap();
    compare(&complete);
}
