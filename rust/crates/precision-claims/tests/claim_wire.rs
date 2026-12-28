//! Complete claim roots over every actual value and examined decision branch.

use precision_attribution::{AttributionRecord, AuthorName, ClientName, TrackingLevel};
use precision_binary_model::{ImageStage, InputIdentity, StageAddress, VirtualAddress};
use precision_claims::{
    Claim, ClaimContent, ClaimStatus, Element, EvidenceClass, EvidenceDetail, FactKey, FactKind,
    ImageAnchor, Producer, ProducerName, ProducerVersion, SourceClass,
};

mod fact_fixtures;
mod wire_support;
use wire_support::assert_root;

#[test]
fn complete_claim_roots_preserve_every_fact_value_and_normalized_optional_field() {
    let input = InputIdentity::from_digest([7; 32]);
    let element = Element::new(input, StageAddress::RuntimeImage(VirtualAddress::new(0)));
    let producer = Producer::builder()
        .name(ProducerName::new("fixture").unwrap())
        .version(ProducerVersion::new("1").unwrap())
        .build();
    let record = AttributionRecord::builder()
        .client(ClientName::new("cli_é").unwrap())
        .author(AuthorName::new("fixture").unwrap())
        .build();
    let dependency = FactKey::builder()
        .element(element)
        .kind(FactKind::Name)
        .build();
    for value in fact_fixtures::values().unwrap() {
        let content = ClaimContent::builder()
            .element(element)
            .value(value)
            .source(SourceClass::DebugInformation)
            .producer(producer.clone())
            .attribution(TrackingLevel::Minimal.project(&record))
            .evidence(EvidenceClass::Exact)
            .anchor(
                ImageAnchor::builder()
                    .input(input)
                    .stage(ImageStage::RuntimeImage)
                    .build(),
            )
            .detail(EvidenceDetail::new("complete\nreason_𐀀").unwrap())
            .dependencies(vec![dependency, dependency])
            .bounds(&precision_resource_bounds::ResourceBounds::default())
            .build()
            .unwrap();
        assert_eq!(content.dependencies(), [dependency]);
        let expected = serde_json::to_value(&content).unwrap();
        assert!(expected.get("anchor").is_none());
        assert!(expected.get("decision").is_none());
        for _ in 0..2 {
            assert_root(&content, &expected);
        }
        let decoded: ClaimContent = serde_json::from_value(expected).unwrap();
        assert_eq!(decoded, content);
        assert_eq!(decoded.id(), content.id());
        for status in [ClaimStatus::Active, ClaimStatus::Retracted] {
            let claim = Claim::new(content.clone()).with_status(status);
            let expected = serde_json::to_value(&claim).unwrap();
            assert_root(&claim, &expected);
            assert_eq!(serde_json::from_value::<Claim>(expected).unwrap(), claim);
        }
    }
}

#[test]
fn complete_decision_graph_retains_both_examined_entry_forms_and_original_hash_scope() {
    use precision_claims::{
        ClaimDecision, ClaimId, EvidenceAddress, EvidenceDigest, ExaminedAnalysis,
        ExaminedNamespace, ExaminedNamespaceEntry, ExaminedNamespaceReference, NamespaceId,
        ReadCertificate, ReadObservation, ReadSelector, RealisationDigest,
    };
    use precision_journal_model::{AnalysisRevision, Sequence};

    let revision = AnalysisRevision::builder()
        .canonical(Sequence::NONE)
        .derived(Sequence::new(u64::MAX))
        .incarnation(InputIdentity::from_digest([3; 32]))
        .view(InputIdentity::from_digest([4; 32]))
        .build();
    let inline = ExaminedNamespace::builder()
        .namespace(NamespaceId::new(InputIdentity::from_digest([1; 32])))
        .read_revision(revision)
        .reads(ReadCertificate::new(vec![
            ReadObservation::builder()
                .selector(ReadSelector::Policy)
                .witness(InputIdentity::from_digest([5; 32]))
                .build(),
        ]))
        .references(Vec::new())
        .build();
    let reference = ExaminedNamespaceReference::builder()
        .namespace(NamespaceId::new(InputIdentity::from_digest([2; 32])))
        .digest(EvidenceDigest::new(InputIdentity::from_digest([6; 32])))
        .realisation(RealisationDigest::new(InputIdentity::from_digest([7; 32])))
        .address(EvidenceAddress::new(InputIdentity::from_digest([8; 32])))
        .read_revision(revision)
        .build();
    let analysis = ExaminedAnalysis::builder()
        .revision(revision)
        .namespaces(vec![
            ExaminedNamespaceEntry::Inline(inline),
            ExaminedNamespaceEntry::Referenced(reference),
        ])
        .build();
    assert_eq!(analysis.validate(), Ok(()));
    let first = ClaimId::from_digest([1; 32]);
    let second = ClaimId::from_digest([2; 32]);
    let decision = ClaimDecision::builder()
        .conflict("09".repeat(32).parse().unwrap())
        .predecessors(vec![second, first, second])
        .analysis(analysis)
        .build()
        .unwrap();
    let expected = serde_json::to_value(&decision).unwrap();
    for _ in 0..2 {
        assert_root(&decision, &expected);
    }
    let conflict = decision.conflict();
    assert_root(&conflict, &serde_json::to_value(conflict).unwrap());
    assert_eq!(
        serde_json::from_value::<ClaimDecision>(expected.clone()).unwrap(),
        decision
    );
    let content_source = serde_json::json!({
        "element":{"input":"01".repeat(32),"address":{"stage":"runtime_image","address":"0"}},
        "value":{"kind":"name","name":"chosen","role":"primary"},
        "source":"human_decision","producer":{"name":"human","version":"1"},
        "attribution":{"level":"minimal","client":"cli"},"evidence":"unanchored",
        "decision":expected,
    });
    let content: ClaimContent = serde_json::from_value(content_source).unwrap();
    let expected = serde_json::to_value(&content).unwrap();
    assert_root(&content, &expected);
    let mut other_history = expected.clone();
    other_history["decision"]["analysis"]["revision"]["view"] = "ff".repeat(32).into();
    let other: ClaimContent = serde_json::from_value(other_history).unwrap();
    assert_eq!(content.id(), other.id());
    assert_ne!(serde_json::to_value(other).unwrap(), expected);
    let claim = Claim::new(content);
    let expected = serde_json::to_value(&claim).unwrap();
    assert_root(&claim, &expected);
    assert_eq!(serde_json::from_value::<Claim>(expected).unwrap(), claim);
}
