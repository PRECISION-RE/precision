use super::*;
use crate::mapping::{
    fact_metadata_mapping::FactMetadataMapping, fact_reference_mapping::FactReferenceMapping,
    stage_mapping::StageMapping,
};
use precision_binary_model::{FileOffset, ImageStage, InputIdentity, StageAddress, VirtualAddress};
use precision_claims::{
    CrossReferenceKind, Element, EvidenceAddress, EvidenceDigest, ExaminedNamespaceEntry,
    ExaminedNamespaceReference, FactComponent, FactKey, FactKind, NamespaceEvidence, NamespaceId,
    NativeQualification, NativeReference, ReadCertificate, ReadObservation, ReadSelector,
    RealisationDigest,
};
use precision_fixtures::survives;
use precision_journal::{AnalysisRevision, Sequence};
use protovalidate_buffa::Validate;

fn identity(label: &[u8]) -> InputIdentity {
    InputIdentity::of_content(label)
}

fn selectors() -> Vec<ReadSelector> {
    let input = identity(b"input");
    vec![
        ReadSelector::Fact {
            fact: FactKey::builder()
                .element(Element::new(
                    input,
                    StageAddress::RuntimeImage(VirtualAddress::new(u64::MAX)),
                ))
                .kind(FactKind::Prototype)
                .build()
                .with_component(FactComponent::Parameter {
                    index: precision_abi::ParameterIndex::new(0),
                }),
        },
        ReadSelector::Enumeration {
            input: None,
            stage: None,
            kind: FactKind::NoReturn,
        },
        ReadSelector::Enumeration {
            input: Some(input),
            stage: Some(ImageStage::FileImage),
            kind: FactKind::NoReturn,
        },
        ReadSelector::Enumeration {
            input: Some(input),
            stage: None,
            kind: FactKind::NoReturn,
        },
        ReadSelector::Enumeration {
            input: None,
            stage: Some(ImageStage::RuntimeImage),
            kind: FactKind::NoReturn,
        },
        ReadSelector::Unmapped {
            input,
            address: VirtualAddress::new(0),
            mapping: identity(b"mapping"),
            kind: FactKind::NoReturn,
        },
        ReadSelector::Upstream {
            namespace: NamespaceId::new(identity(b"upstream")),
        },
        ReadSelector::Selection,
        ReadSelector::Policy,
    ]
}

fn check_selector(source: &ReadSelector, projected: &wire::AnalysisReadSelector) {
    use wire::analysis_read_selector::Query;
    match (source, projected.query.as_ref().unwrap()) {
        (ReadSelector::Fact { fact }, Query::Fact(held)) => {
            assert_eq!(FactReferenceMapping::parse(held).unwrap(), *fact);
        }
        (ReadSelector::Enumeration { input, stage, kind }, Query::Enumeration(held)) => {
            assert_eq!(held.input, input.map(|value| value.to_string()));
            let expected_stage = stage.map(|value| match value {
                ImageStage::FileImage => precision_contract::precision::location::v1::ImageStage::IMAGE_STAGE_FILE_IMAGE,
                ImageStage::RuntimeImage => precision_contract::precision::location::v1::ImageStage::IMAGE_STAGE_RUNTIME_IMAGE,
            });
            assert_eq!(
                held.stage.map(|value| value.as_known().unwrap()),
                expected_stage
            );
            assert_eq!(FactMetadataMapping::parse_kind(held.kind).unwrap(), *kind);
        }
        (
            ReadSelector::Unmapped {
                input,
                address,
                mapping,
                kind,
            },
            Query::Unmapped(held),
        ) => {
            assert_eq!(held.input, input.to_string());
            assert_eq!(held.address, address.get());
            assert_eq!(held.mapping, mapping.to_string());
            assert_eq!(FactMetadataMapping::parse_kind(held.kind).unwrap(), *kind);
        }
        (ReadSelector::Upstream { namespace }, Query::UpstreamNamespace(held)) => {
            assert_eq!(held, &namespace.identity().to_string());
        }
        (ReadSelector::Selection, Query::Selection(held))
        | (ReadSelector::Policy, Query::Policy(held)) => assert!(*held),
        (original, projected) => panic!("selector changed: {original:?} became {projected:?}"),
    }
}

#[test]
fn every_selector_preserves_complete_identity_presence_and_codecs() {
    for selector in selectors() {
        let projected = AnalysisEvidenceMapping::selector(&selector);
        assert!(projected.validate().is_ok());
        check_selector(&selector, &projected);
        survives(&projected);
    }
}

fn evidence() -> ExaminedAnalysis {
    let revision = AnalysisRevision::builder()
        .canonical(Sequence::new(u64::MAX))
        .incarnation(identity(b"store"))
        .derived(Sequence::NONE)
        .view(identity(b"current-view"))
        .build();
    let original_revision = AnalysisRevision::builder()
        .canonical(Sequence::NONE)
        .incarnation(revision.incarnation)
        .derived(Sequence::new(u64::MAX))
        .view(identity(b"original-view"))
        .build();
    let references = vec![
        NativeReference::builder()
            .input(identity(b"input"))
            .instruction(VirtualAddress::new(u64::MAX))
            .source(StageAddress::FileImage(FileOffset::new(0)))
            .target(StageAddress::RuntimeImage(VirtualAddress::new(u64::MAX)))
            .kind(CrossReferenceKind::Call)
            .bytes(vec![0xff, 0x00, 0x80])
            .build(),
    ];
    let reads = ReadCertificate::new(
        selectors()
            .into_iter()
            .map(|selector| {
                ReadObservation::builder()
                    .selector(selector)
                    .witness(identity(b"outcome"))
                    .build()
            })
            .collect(),
    );
    let mut namespaces: Vec<_> = [b"first".as_slice(), b"second".as_slice()]
        .into_iter()
        .map(|label| {
            ExaminedNamespaceEntry::Inline(
                ExaminedNamespace::builder()
                    .namespace(NamespaceId::new(identity(label)))
                    .read_revision(original_revision)
                    .reads(reads.clone())
                    .references(references.clone())
                    .build(),
            )
        })
        .collect();
    namespaces.sort_by_key(ExaminedNamespaceEntry::namespace);
    ExaminedAnalysis::builder()
        .revision(revision)
        .namespaces(namespaces)
        .build()
}

fn check_revision(source: AnalysisRevision, projected: &wire::AnalysisRevision) {
    assert_eq!(projected.canonical, source.canonical.get());
    assert_eq!(projected.derived, source.derived.get());
    assert_eq!(projected.incarnation, source.incarnation.to_string());
    assert_eq!(projected.view, source.view.to_string());
}

#[test]
fn original_namespaces_reads_bytes_and_full_counters_survive_both_codecs() {
    let original = evidence();
    original.validate().unwrap();
    let projected = ExaminedAnalysisMapping::analysis(&original);
    projected.validate().unwrap();
    check_revision(original.revision, projected.revision.as_option().unwrap());
    assert_eq!(projected.namespaces.len(), original.namespaces.len());
    for (entry, held) in original.namespaces.iter().zip(&projected.namespaces) {
        let ExaminedNamespaceEntry::Inline(source) = entry else {
            panic!("the fixture holds inline entries");
        };
        assert_eq!(held.namespace_id, source.namespace.identity().to_string());
        check_revision(
            source.read_revision,
            held.read_revision.as_option().unwrap(),
        );
        assert_eq!(held.reads.len(), source.reads.observations().len());
        for (read, observation) in source.reads.observations().iter().zip(&held.reads) {
            check_selector(read.selector(), observation.selector.as_option().unwrap());
            assert_eq!(observation.witness, read.witness().to_string());
        }
        assert_eq!(held.references.len(), source.references.len());
        for (reference, retained) in source.references.iter().zip(&held.references) {
            assert_eq!(retained.input, reference.input().to_string());
            assert_eq!(retained.instruction, reference.instruction().get());
            assert_eq!(retained.instruction_bytes.as_slice(), reference.bytes());
            assert_eq!(
                retained.kind.as_known(),
                Some(wire::CrossReferenceKind::CROSS_REFERENCE_KIND_CALL)
            );
            let start = retained.source.as_option().unwrap();
            let end = retained.target.as_option().unwrap();
            assert_eq!(
                StageMapping::parse_address(start.stage, start.address).unwrap(),
                reference.source()
            );
            assert_eq!(
                StageMapping::parse_address(end.stage, end.address).unwrap(),
                reference.target()
            );
        }
    }
    survives(&projected);
    let json = serde_json::to_string(&projected).unwrap();
    assert!(json.contains("\"18446744073709551615\""));
}

#[test]
fn an_evidence_record_names_its_namespace_and_set_and_carries_only_its_content() {
    let content = evidence();
    let ExaminedNamespaceEntry::Inline(source) = &content.namespaces[0] else {
        panic!("the fixture holds inline entries");
    };
    let record = NamespaceEvidence {
        namespace: source.namespace,
        reads: source.reads.clone(),
        qualification: NativeQualification {
            references: source.references.clone(),
            return_reads: Vec::new(),
            return_queries: Vec::new(),
            mapping: identity(b"mapping"),
            refusals: Vec::new(),
        },
    };
    let set = EvidenceAddress::new(identity(b"evidence-set"));
    let projected = project_at_memory_boundary(&record, set);
    projected.validate().unwrap();
    assert_eq!(
        projected.namespace_id,
        source.namespace.identity().to_string()
    );
    assert_eq!(
        projected.evidence_address,
        identity(b"evidence-set").to_string()
    );
    assert_eq!(projected.reads.len(), source.reads.observations().len());
    assert_eq!(projected.references.len(), source.references.len());
    survives(&projected);
}

/// Project the complete record with and without room for the last byte while the source remains live.
fn project_at_memory_boundary(
    record: &NamespaceEvidence,
    address: EvidenceAddress,
) -> wire::NamespaceEvidence {
    use crate::mapping::NativeListingMapping;
    use precision_pass_host::PassBudget;
    use precision_resource_bounds::ResourceBounds;

    let source = precision_project_format::encode_identity(record)
        .unwrap()
        .len();
    let run = |bounds: ResourceBounds, retained: usize| {
        let context =
            precision_fixtures::checked_pass_context(&bounds, PassBudget::resource_declarations());
        let mut budget = PassBudget::new(&context);
        budget.charge_payload(retained).unwrap();
        let reply = NativeListingMapping::project_examined_evidence(record, address, &mut budget);
        (reply, budget.charged_bytes())
    };
    let (projected, bytes) = run(ResourceBounds::default(), source);
    let projected = projected.unwrap();
    let nested = projected.reads.len()
        * (size_of::<wire::AnalysisReadObservation>() + size_of::<wire::AnalysisReadSelector>())
        + projected.references.len() * size_of::<wire::QualifiedInstructionReference>();
    assert!(bytes >= u64::try_from(source + nested).unwrap());
    let exact = ResourceBounds::builder().pass_memory_bytes(bytes).build();
    assert_eq!(run(exact, source).0.unwrap(), projected);
    let short = ResourceBounds::builder()
        .pass_memory_bytes(bytes - 1)
        .build();
    assert_eq!(run(short, 0).0.unwrap(), projected);
    assert_eq!(
        run(short, source).0.unwrap_err().code,
        connectrpc::ErrorCode::ResourceExhausted
    );
    projected
}

#[test]
fn a_referenced_namespace_names_the_realisation_that_produced_it_and_an_inline_one_names_none() {
    let read_revision = AnalysisRevision::builder()
        .canonical(Sequence::NONE)
        .incarnation(identity(b"store"))
        .derived(Sequence::new(1))
        .view(identity(b"view"))
        .build();
    let referenced = ExaminedNamespaceEntry::Referenced(
        ExaminedNamespaceReference::builder()
            .namespace(NamespaceId::new(identity(b"referenced")))
            .digest(EvidenceDigest::new(identity(b"digest")))
            .realisation(RealisationDigest::new(identity(b"realisation")))
            .read_revision(read_revision)
            .address(EvidenceAddress::new(identity(b"address")))
            .build(),
    );
    let projected = ExaminedAnalysisMapping::namespace(&referenced);
    assert_eq!(projected.realisation, identity(b"realisation").to_string());
    assert_eq!(projected.evidence_address, identity(b"address").to_string());
    let inline = ExaminedAnalysisMapping::namespace(&evidence().namespaces[0]);
    assert_eq!(inline.realisation, "");
    assert_eq!(inline.evidence_address, "");
}
