use std::sync::Arc;

use precision_attribution::{ClientName, MinimalAttribution, TrackedAttribution};
use precision_binary_model::{FileOffset, InputIdentity, StageAddress};
use precision_claims::{
    Claim, ClaimContent, Element, EvidenceClass, FactKind, FactValue, NameRole, NamespaceId,
    Policy, Producer, ProducerName, ProducerVersion, ReturnBehavior, ScopedResolvedFacts,
    SelectedAnalysis, SelectedAnalysisSet, SourceClass, SymbolName,
};
use precision_clock::ManualClock;
use precision_pass_host::{PassBudget, PassContext, PassStop};
use precision_project_format::ProjectManifest;
use precision_resource_bounds::{BoundRole, ResourceBound, ResourceBounds, ResourceRunOwner};
use precision_wire_model::WireSequence;

use super::{
    checked_witness_scope, enumeration_witness::EnumerationWitness,
    selection_witness::SelectionWitness,
};

fn context() -> (PassContext, Arc<ManualClock>, ResourceBounds) {
    let bounds = ResourceBounds::default();
    let (_owner, context, clock) = context_under(&bounds);
    (context, clock, bounds)
}

/// A pass under `bounds` with the owner of its run and the clock of its deadline.
fn context_under(bounds: &ResourceBounds) -> (ResourceRunOwner, PassContext, Arc<ManualClock>) {
    let mut declarations = PassBudget::resource_declarations();
    declarations.declare(ResourceBound::PassTimeBudget, BoundRole::Attestation);
    let owner = ResourceRunOwner::builder()
        .bounds(bounds)
        .declarations(&declarations)
        .build();
    let clock = Arc::new(ManualClock::new());
    let context = PassContext::builder()
        .resources(owner.resources())
        .deadline(precision_pass_host::Deadline::starting_with(
            clock.clone(),
            bounds.pass_time_budget(),
        ))
        .build();
    (owner, context, clock)
}

/// One selector of each kind, about `identity` where the kind names something.
fn every_selector(identity: InputIdentity) -> [precision_claims::ReadSelector; 6] {
    use precision_binary_model::VirtualAddress;
    use precision_claims::{FactKey, ReadSelector};

    let kind = FactKind::NoReturn;
    let element = Element::new(identity, StageAddress::FileImage(FileOffset::new(1)));
    [
        ReadSelector::Fact {
            fact: FactKey::builder().element(element).kind(kind).build(),
        },
        ReadSelector::Enumeration {
            input: None,
            stage: None,
            kind,
        },
        ReadSelector::Unmapped {
            input: identity,
            address: VirtualAddress::new(1),
            mapping: identity,
            kind,
        },
        ReadSelector::Upstream {
            namespace: NamespaceId::new(identity),
        },
        ReadSelector::Selection,
        ReadSelector::Policy,
    ]
}

#[test]
fn selection_witness_preserves_the_first_deadline_and_stops_before_the_next_entry() {
    let (context, clock, bounds) = context();
    let candidate = crate::derived::storage::all_kinds_candidate();
    let selected_by = TrackedAttribution::Minimal(MinimalAttribution::new(
        ClientName::new("witness-deadline").unwrap(),
    ));
    let selections = [b"first".as_slice(), b"second".as_slice()]
        .into_iter()
        .map(|bytes| {
            SelectedAnalysis::builder()
                .namespace(NamespaceId::new(InputIdentity::of_content(bytes)))
                .request(candidate.recipe.request.clone())
                .selected_by(selected_by.clone())
                .build()
        })
        .collect();
    let manifest = ProjectManifest::builder()
        .selected_analysis(SelectedAnalysisSet::new(selections).unwrap())
        .build();
    let mut visited = 0;
    let result = checked_witness_scope(&context, |guard| {
        let view = SelectionWitness {
            manifest: &manifest,
            checkpoint: guard,
        };
        let stopped = view.visit_elements(&mut |_| {
            visited += 1;
            clock.advance(bounds.pass_time_budget());
            std::ops::ControlFlow::Continue(())
        });
        assert!(stopped.is_break());
        Ok(std::ops::ControlFlow::Break(()))
    });
    assert_eq!(visited, 1);
    assert!(matches!(
        result,
        Err(crate::JournalError::Derived(crate::DerivedError::Graph(
            PassStop::DeadlineReached
        )))
    ));
}

#[test]
fn enumeration_checks_deadline_before_a_skipped_fact() {
    let (context, clock, bounds) = context();
    let input = InputIdentity::of_content(b"enumeration");
    let producer = Producer::builder()
        .name(ProducerName::new("witness-test").unwrap())
        .version(ProducerVersion::new("1.0.0").unwrap())
        .build();
    let attribution = TrackedAttribution::Minimal(MinimalAttribution::new(
        ClientName::new("witness-test").unwrap(),
    ));
    let claim = |offset, value| {
        Claim::new(
            ClaimContent::builder()
                .bounds(&bounds)
                .element(Element::new(
                    input,
                    StageAddress::FileImage(FileOffset::new(offset)),
                ))
                .value(value)
                .source(SourceClass::DebugInformation)
                .producer(producer.clone())
                .attribution(attribution.clone())
                .evidence(EvidenceClass::Exact)
                .build()
                .unwrap(),
        )
    };
    let claims = [
        claim(
            1,
            FactValue::NoReturn {
                behavior: ReturnBehavior::Returns,
            },
        ),
        claim(
            2,
            FactValue::Name {
                name: SymbolName::new("second").unwrap(),
                role: NameRole::Primary,
            },
        ),
    ];
    let memory = precision_resource_bounds::ScopedMemory::new(&context);
    let policy = Policy::default();
    let inputs = [input];
    let resolution = ScopedResolvedFacts::collect(&claims, &policy, &inputs, &memory, &mut || {
        context.checkpoint()
    })
    .unwrap();
    assert_eq!(resolution.facts().len(), 2);
    assert_eq!(resolution.facts()[0].fact().kind(), FactKind::NoReturn);
    assert_eq!(resolution.facts()[1].fact().kind(), FactKind::Name);
    let mut visited = 0;
    let result = checked_witness_scope(&context, |guard| {
        let view = EnumerationWitness {
            resolution: &resolution,
            input: None,
            stage: None,
            kind: FactKind::NoReturn,
            checkpoint: guard,
        };
        let stopped = view.visit_elements(&mut |_| {
            visited += 1;
            clock.advance(bounds.pass_time_budget());
            std::ops::ControlFlow::Continue(())
        });
        assert!(stopped.is_break());
        Ok(std::ops::ControlFlow::Break(()))
    });
    assert_eq!(visited, 1);
    assert!(matches!(
        result,
        Err(crate::JournalError::Derived(crate::DerivedError::Graph(
            PassStop::DeadlineReached
        )))
    ));
}

#[test]
fn earlier_wire_faults_precede_the_observation_deadline_for_every_selector() {
    use precision_resource_bounds::ScopedMemory;
    use precision_wire_model::{NodeVisitor, ProjectionError, WireValue, project, visit_child};
    use std::ops::ControlFlow;

    #[derive(Debug)]
    struct MissingRoot;
    impl WireValue for MissingRoot {
        fn visit_root(&self, _: &mut NodeVisitor<'_>) -> ControlFlow<()> {
            ControlFlow::Continue(())
        }
    }

    let bounds = ResourceBounds::builder().pass_memory_bytes(0).build();
    let (owner, context, clock) = context_under(&bounds);
    let memory = ScopedMemory::new(&context);
    let identity = InputIdentity::of_content(b"prior-wire-fault");
    let manifest = ProjectManifest::builder().build();
    let (source_context, _, _) = self::context();
    let source_memory = ScopedMemory::new(&source_context);
    let resolution = ScopedResolvedFacts::collect(
        &[],
        manifest.policy(),
        manifest.inputs(),
        &source_memory,
        &mut || source_context.checkpoint(),
    )
    .unwrap();
    let catalog = crate::derived::DerivedCatalog::builder()
        .incarnation(identity)
        .revision(crate::Sequence::new(0))
        .namespaces(std::collections::BTreeMap::new())
        .build();
    let selectors = every_selector(identity);
    let exercise_protocol = || {
        project(&0_u8, &mut |_| {
            assert!(visit_child(&MissingRoot, &mut |_| ControlFlow::Continue(())).is_break());
            for selector in &selectors {
                let result =
                    super::observe_checked(selector, &manifest, &resolution, &catalog, &memory);
                assert!(matches!(
                    result,
                    Err(crate::JournalError::Derived(
                        crate::DerivedError::Projection(ProjectionError::ZeroRoot)
                    ))
                ));
                assert_eq!(memory.retained_bytes(), 0);
            }
            assert_eq!(
                project(manifest.policy(), &mut |_| panic!(
                    "prior fault reached policy consumer"
                )),
                Err(ProjectionError::ZeroRoot)
            );
            ControlFlow::Break(())
        })
    };
    assert_eq!(exercise_protocol(), Err(ProjectionError::ZeroRoot));
    assert!(owner.validate_publication().is_ok());

    let exercise_typed = || {
        precision_wire_model::with_typed_failure_scope(|capture| {
            assert_eq!(capture.capture(), Ok(true));
            for selector in &selectors {
                assert!(matches!(
                    super::observe_checked(selector, &manifest, &resolution, &catalog, &memory),
                    Ok(ControlFlow::Break(()))
                ));
                assert_eq!(memory.retained_bytes(), 0);
            }
            assert_eq!(
                project(manifest.policy(), &mut |_| panic!(
                    "typed stop reached policy consumer"
                )),
                Ok(precision_wire_model::Projection::Stopped)
            );
            Err::<(), _>(std::io::Error::other("first typed refusal"))
        })
    };
    assert!(
        matches!(exercise_typed(), Err(precision_wire_model::TypedFailureBoundaryError::Operation(cause)) if cause.to_string() == "first typed refusal")
    );
    assert!(owner.validate_publication().is_ok());
    clock.advance(bounds.pass_time_budget());
    assert_eq!(exercise_protocol(), Err(ProjectionError::ZeroRoot));
    assert!(
        matches!(exercise_typed(), Err(precision_wire_model::TypedFailureBoundaryError::Operation(cause)) if cause.to_string() == "first typed refusal")
    );
}
