//! Serde parity of the stored-bytes roots: each root's serde text is validated from the source and its count,
//! hash, compare and output agree with the owned record and identity codecs, in both modes.

#![forbid(unsafe_code)]
#![expect(
    clippy::unwrap_used,
    reason = "the fixture values are valid by construction"
)]

use precision_attribution::{AttributionRecord, AuthorName, ClientName, TrackingLevel};
use precision_binary_model::{InputIdentity, StageAddress, VirtualAddress};
use precision_claims::{
    AnalysisRequest, ClaimContent, Element, EvidenceClass, FactKey, FactKind, FactValue, NameRole,
    NamespaceEvidence, NamespaceId, NativeQualification, Producer, ProducerName, ProducerVersion,
    ReadCertificate, ReadObservation, ReadSelector, SelectedAnalysis, SelectedAnalysisSet,
    SourceClass, SymbolName,
};
use precision_project_format::EmissionMode;
use precision_resource_bounds::ResourceBounds;
use precision_types::IntegerValue;

#[path = "support/source_parity.rs"]
mod source_parity;

const MODES: [EmissionMode; 2] = [EmissionMode::Record, EmissionMode::Identity];

/// Items of the huge integer: far above the scratch allowance of one fixture record.
const HUGE_INTEGER_BYTES: usize = 8193;

fn namespace_evidence(observations: usize) -> NamespaceEvidence {
    let input = InputIdentity::of_content(b"input");
    NamespaceEvidence {
        namespace: NamespaceId::new(input),
        reads: ReadCertificate::new(
            (0..observations)
                .map(|index| {
                    ReadObservation::builder()
                        .selector(ReadSelector::Policy)
                        .witness(InputIdentity::of_content(&index.to_le_bytes()))
                        .build()
                })
                .collect(),
        ),
        qualification: NativeQualification {
            references: Vec::new(),
            return_reads: vec![VirtualAddress::new(1)],
            return_queries: Vec::new(),
            mapping: input,
            refusals: Vec::new(),
        },
    }
}

fn element(address: u64) -> Element {
    Element::new(
        InputIdentity::of_content(b"image"),
        StageAddress::RuntimeImage(VirtualAddress::new(address)),
    )
}

fn key(address: u64) -> FactKey {
    FactKey::builder()
        .element(element(address))
        .kind(FactKind::Name)
        .build()
}

fn claim_content(dependencies: Vec<FactKey>) -> ClaimContent {
    let record = AttributionRecord::builder()
        .client(ClientName::new("cli").unwrap())
        .author(AuthorName::new("author").unwrap())
        .build();
    ClaimContent::builder()
        .bounds(&ResourceBounds::default())
        .element(element(0x1000))
        .value(FactValue::Name {
            name: SymbolName::new("main").unwrap(),
            role: NameRole::Primary,
        })
        .source(SourceClass::DebugInformation)
        .producer(
            Producer::builder()
                .name(ProducerName::new("pdb-import").unwrap())
                .version(ProducerVersion::new("1.0.0").unwrap())
                .build(),
        )
        .attribution(TrackingLevel::Complete.project(&record))
        .evidence(EvidenceClass::Exact)
        .dependencies(dependencies)
        .build()
        .unwrap()
}

fn selection(recipe: &[u8], author: &str) -> SelectedAnalysis {
    SelectedAnalysis::builder()
        .namespace(NamespaceId::new(InputIdentity::of_content(recipe)))
        .request(
            AnalysisRequest::builder()
                .input(InputIdentity::of_content(b"original binary"))
                .producer(
                    Producer::builder()
                        .name(ProducerName::new("set-parity-fixture").unwrap())
                        .version(ProducerVersion::new("1.0.0").unwrap())
                        .build(),
                )
                .additional_entries(vec![VirtualAddress::new(16)])
                .minimum_string_characters(4)
                .build(),
        )
        .selected_by(
            TrackingLevel::Complete.project(
                &AttributionRecord::builder()
                    .client(ClientName::new("fixture-client").unwrap())
                    .author(AuthorName::new(author).unwrap())
                    .build(),
            ),
        )
        .build()
}

#[test]
fn namespace_evidence_text_agrees_with_the_owned_codecs_in_both_modes() {
    for observations in [0, 1, 64] {
        let owned = namespace_evidence(observations);
        let text = serde_json::to_vec(&owned).unwrap();
        source_parity::parity::<NamespaceEvidence>(&text, &MODES);
    }
}

#[test]
fn claim_content_text_agrees_with_the_owned_codecs_in_both_modes() {
    for dependencies in [
        Vec::new(),
        vec![key(0x1000)],
        vec![key(0x1000), key(0x2000), key(0x3000)],
    ] {
        let owned = claim_content(dependencies);
        let text = serde_json::to_vec(&owned).unwrap();
        source_parity::parity::<ClaimContent>(&text, &MODES);
    }
}

#[test]
fn integer_value_text_agrees_with_the_owned_codecs_in_both_modes() {
    for bytes in [
        vec![0],
        vec![0, 128],
        vec![128],
        vec![255, 127],
        vec![127; HUGE_INTEGER_BYTES],
    ] {
        let owned = IntegerValue::from_canonical_bytes_be(&bytes).unwrap();
        let text = serde_json::to_vec(&owned).unwrap();
        source_parity::parity::<IntegerValue>(&text, &MODES);
    }
}

#[test]
fn selected_analysis_set_text_agrees_with_the_owned_codecs_in_both_modes() {
    let set = SelectedAnalysisSet::new(vec![
        selection(b"first recipe", "first user"),
        selection(b"second recipe", "second user"),
    ])
    .unwrap();
    let text = serde_json::to_vec(&set).unwrap();
    source_parity::parity::<SelectedAnalysisSet>(&text, &MODES);
}
