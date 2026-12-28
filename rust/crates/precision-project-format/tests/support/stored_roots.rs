//! The six stored roots of the source validation, one canonical sample of each, and the verdict a stored text gets.
//!
//! The oracle of every cell is the real root type: the same text goes through `serde_json::from_slice` (which runs
//! the model constructors) and through the source path, and the stage class of a refusal is read from the typed
//! error, never from a message.
#![cfg(test)]

use std::convert::Infallible;
use std::ops::ControlFlow;

use precision_attribution::{AttributionRecord, AuthorName, ClientName, TrackingLevel};
use precision_binary_model::{InputIdentity, StageAddress, VirtualAddress};
use precision_claims::{
    AnalysisRequest, Claim, ClaimContent, Element, EvidenceClass, FactKey, FactKind, FactValue,
    NameRole, NamespaceEvidence, NamespaceId, NativeQualification, Producer, ProducerName,
    ProducerVersion, ReadCertificate, ReadObservation, ReadSelector, SelectedAnalysis,
    SelectedAnalysisSet, SourceClass, SymbolName,
};
use precision_project_format::{
    CountSink, EmissionMode, HashSink, ModelSourceError, SourceDocument, SourceError,
    StoredRootError, emit_scoped, encode_record, validate_stored_root,
};
use precision_resource_bounds::ScopedMemory;
use precision_resource_bounds::{ResourceBound, ResourceBounds, RunAttestation};
use precision_types::IntegerValue;
use precision_wire_model::{Projection, SourceModel, WireValue};
use serde::{Serialize, de::DeserializeOwned};

use super::source_parity;

/// Both emission modes: every accepted text must agree with the owned codecs in each.
pub(super) const MODES: [EmissionMode; 2] = [EmissionMode::Record, EmissionMode::Identity];

/// The stage a stored text is refused at, in the order the adopted stage contract checks them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Stage {
    /// The text is not JSON the grammar accepts: lexical or grammar refusal before any model.
    Malformed,
    /// The text is JSON the model refuses: shape, schema, domain or numeric qualification.
    Model,
    /// The text is accepted by the model but is not its canonical spelling.
    NotCanonical,
    /// The configured pass-memory allowance refuses the text before any model reads it: a resource refusal, not damage.
    Admission,
}

/// What the source path does with a text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Verdict {
    /// The text projects, and every sink agrees with the owned codecs.
    Accepted,
    /// The text is refused at this stage.
    Refused(Stage),
}

/// The verdict of the source path for `text` as `Root`, with no sink reached when the text is refused.
pub(super) fn source_verdict<Root: SourceModel>(text: &[u8]) -> Verdict {
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let verdict = match SourceDocument::parse(text, &memory) {
        Err(_) => Verdict::Refused(Stage::Malformed),
        Ok(document) => {
            let mut reached = false;
            let outcome = document.with_model::<Root, Infallible>(&mut |_| {
                reached = true;
                Ok(ControlFlow::Continue(()))
            });
            match outcome {
                Ok(Projection::Completed) => Verdict::Accepted,
                Ok(Projection::Stopped) => panic!("a source projection stopped without a stop"),
                Err(error) => {
                    assert!(!reached, "a refused text reached the sink");
                    Verdict::Refused(stage_of(&error))
                }
            }
        }
    };
    assert_eq!(memory.retained_bytes(), 0, "the source retained bytes");
    verdict
}

/// The verdict of the production validation entry for `text` as `Root` in `mode`, with its scratch released.
pub(super) fn stored_verdict<Root: SourceModel>(text: &[u8], mode: EmissionMode) -> Verdict {
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let verdict = match validate_stored_root::<Root, _>(text, mode, &memory) {
        Ok(ControlFlow::Continue(())) => Verdict::Accepted,
        Ok(ControlFlow::Break(())) => panic!("unexpected stored validation stop"),
        Err(StoredRootError::Source { source } | StoredRootError::ReplaySource { source }) => {
            Verdict::Refused(match source {
                SourceError::UnreportedTypedFailure => panic!("typed source stop has no cause"),
                SourceError::Checkpoint { source, .. } => match source {},
                SourceError::Lexical { .. }
                | SourceError::Grammar(_)
                | SourceError::Structure(_)
                | SourceError::Visitor { .. }
                | SourceError::Stopped { .. }
                | SourceError::InvalidOffset { .. } => Stage::Malformed,
                SourceError::Scratch(_)
                | SourceError::Admission { .. }
                | SourceError::DiagnosticPreparation { .. }
                | SourceError::ScratchPreparation { .. }
                | SourceError::Allocation { .. } => Stage::Admission,
                SourceError::Projection { .. }
                | SourceError::Occurrence { .. }
                | SourceError::Acquisition { .. }
                | SourceError::BufferedDepth { .. } => Stage::Model,
            })
        }
        Err(StoredRootError::Model { source }) => {
            Verdict::Refused(if format!("{source:?}").contains("NotCanonical") {
                Stage::NotCanonical
            } else {
                Stage::Model
            })
        }
        Err(StoredRootError::Emission { .. }) => Verdict::Refused(Stage::Model),
        Err(StoredRootError::CheckedEmission { source }) => {
            panic!("unchecked stored root returned checked emission: {source}")
        }
        Err(StoredRootError::NotCanonical) => Verdict::Refused(Stage::NotCanonical),
    };
    assert_eq!(memory.retained_bytes(), 0, "the validation retained bytes");
    verdict
}

/// The verdict of the source path for `text` as `Root` under a pass-memory limit of `limit` bytes, with the
/// allocator peak of the projection and of the count and hash emissions it feeds.
///
/// The peak is the requested layout peak: it must stay within `limit` whatever the length of the text.
pub(super) fn bounded_verdict<Root: SourceModel>(text: &[u8], limit: u64) -> (Verdict, u64) {
    let mut bounds = ResourceBounds::default();
    bounds.set_limit(ResourceBound::PassMemory, limit);
    let memory = ScopedMemory::new(&bounds);
    let mut verdict = None;
    let measured = allocation_counter::measure(|| {
        verdict = Some(match SourceDocument::parse(text, &memory) {
            Err(_) => Verdict::Refused(Stage::Malformed),
            Ok(document) => {
                let mut emission_failure = None;
                let outcome = document.with_model::<Root, Infallible>(&mut |value| {
                    let mut count = CountSink::default();
                    if let Err(error) = emit_scoped(value, EmissionMode::Record, &mut count) {
                        emission_failure = Some(error);
                        return Ok(ControlFlow::Break(()));
                    }
                    let mut hash = HashSink::new();
                    if let Err(error) = emit_scoped(value, EmissionMode::Record, &mut hash) {
                        emission_failure = Some(error);
                        return Ok(ControlFlow::Break(()));
                    }
                    Ok(ControlFlow::Continue(()))
                });
                if let Some(error) = emission_failure {
                    panic!("emission failed: {error:?}; enclosing projection: {outcome:?}");
                }
                match outcome {
                    Ok(Projection::Completed) => Verdict::Accepted,
                    Ok(Projection::Stopped) => panic!("a source projection stopped without a stop"),
                    Err(error) => Verdict::Refused(stage_of(&error)),
                }
            }
        });
    });
    assert_eq!(
        measured.bytes_current, 0,
        "the projection leaked an allocation"
    );
    assert_eq!(memory.retained_bytes(), 0, "the source retained bytes");
    (verdict.unwrap(), measured.bytes_max)
}
/// The stage class of a model projection refusal.
fn stage_of<A, D, V>(error: &ModelSourceError<A, D, V>) -> Stage
where
    A: std::error::Error + 'static,
    D: std::error::Error + 'static,
    V: std::error::Error + 'static,
{
    let debug = format!("{error:?}");
    if debug.contains("Admission {") {
        Stage::Admission
    } else if debug.contains("NotCanonical") {
        Stage::NotCanonical
    } else {
        Stage::Model
    }
}

/// Asserts the cell of `text` as `Root`: the source verdict is `expected`, serde agrees on whether the text is
/// accepted, and an accepted text agrees with the owned count, hash, compare and write in both modes.
///
/// A text serde accepts but the canonical emission does not reproduce is expected `NotCanonical`.
pub(super) fn cell<Root>(text: &[u8], expected: Verdict)
where
    Root: SourceModel + DeserializeOwned + Serialize + WireValue,
{
    let verdict = source_verdict::<Root>(text);
    assert_eq!(
        verdict,
        expected,
        "the source verdict of {}",
        describe(text)
    );
    let owned = serde_json::from_slice::<Root>(text);
    let canonical_spelling = owned
        .as_ref()
        .is_ok_and(|value| encode_record(value).is_ok_and(|record| record == text));
    let expected_stored = match expected {
        Verdict::Accepted if !canonical_spelling => Verdict::Refused(Stage::NotCanonical),
        other => other,
    };
    assert_eq!(
        stored_verdict::<Root>(text, EmissionMode::Record),
        expected_stored,
        "the production verdict of {}",
        describe(text)
    );
    match (expected, owned) {
        (Verdict::Accepted, Ok(_)) => source_parity::parity::<Root>(text, &MODES),
        (Verdict::Refused(Stage::NotCanonical), Ok(owned)) => {
            assert_ne!(
                encode_record(&owned).unwrap(),
                text,
                "serde accepts the text and the record form is not its spelling: {}",
                describe(text)
            );
        }
        (Verdict::Refused(_), Err(_)) => {}
        (expected, owned) => panic!(
            "serde and the source disagree on {}: expected {expected:?}, serde {}",
            describe(text),
            owned.map_or_else(
                |error| format!("refuses ({error})"),
                |_| "accepts".to_owned()
            )
        ),
    }
}

/// A short printable form of a text for failure messages.
fn describe(text: &[u8]) -> String {
    let shown = &text[..text.len().min(160)];
    format!("{} ({} bytes)", String::from_utf8_lossy(shown), text.len())
}

/// The canonical text of `owned`.
pub(super) fn canonical<Root: Serialize>(owned: &Root) -> Vec<u8> {
    serde_json::to_vec(owned).unwrap()
}

fn input() -> InputIdentity {
    InputIdentity::of_content(b"input")
}

pub(super) fn element(address: u64) -> Element {
    Element::new(
        InputIdentity::of_content(b"image"),
        StageAddress::RuntimeImage(VirtualAddress::new(address)),
    )
}

pub(super) fn fact_key(address: u64) -> FactKey {
    FactKey::builder()
        .element(element(address))
        .kind(FactKind::Name)
        .build()
}

fn attribution() -> precision_attribution::TrackedAttribution {
    let record = AttributionRecord::builder()
        .client(ClientName::new("cli").unwrap())
        .author(AuthorName::new("author").unwrap())
        .build();
    TrackingLevel::Complete.project(&record)
}

/// Evidence whose read certificate holds `observations` distinct policy reads and one fact read.
pub(super) fn namespace_evidence(observations: usize) -> NamespaceEvidence {
    let mut reads: Vec<_> = (0..observations)
        .map(|index| {
            ReadObservation::builder()
                .selector(ReadSelector::Policy)
                .witness(InputIdentity::of_content(&index.to_le_bytes()))
                .build()
        })
        .collect();
    reads.push(
        ReadObservation::builder()
            .selector(ReadSelector::Fact {
                fact: fact_key(0x40),
            })
            .witness(InputIdentity::of_content(b"fact"))
            .build(),
    );
    NamespaceEvidence {
        namespace: NamespaceId::new(input()),
        reads: ReadCertificate::new(reads),
        qualification: NativeQualification {
            references: Vec::new(),
            return_reads: vec![VirtualAddress::new(1)],
            return_queries: Vec::new(),
            mapping: input(),
            refusals: Vec::new(),
        },
    }
}

/// Content with the given dependency list.
pub(super) fn claim_content(dependencies: Vec<FactKey>) -> ClaimContent {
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
        .attribution(attribution())
        .evidence(EvidenceClass::Exact)
        .dependencies(dependencies)
        .build()
        .unwrap()
}

/// The stored claim of the content above at `address`.
pub(super) fn claim(address: u64) -> Claim {
    Claim::new(
        ClaimContent::builder()
            .bounds(&ResourceBounds::default())
            .element(element(address))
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
            .attribution(attribution())
            .evidence(EvidenceClass::Exact)
            .build()
            .unwrap(),
    )
}

/// Two selections of distinct recipes.
pub(super) fn selected_analysis_set() -> SelectedAnalysisSet {
    SelectedAnalysisSet::new(vec![
        selection(b"first recipe"),
        selection(b"second recipe"),
    ])
    .unwrap()
}

fn selection(recipe: &[u8]) -> SelectedAnalysis {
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
        .selected_by(attribution())
        .build()
}

/// The integer of `bytes` as minimal signed big-endian bytes.
pub(super) fn integer(bytes: &[u8]) -> IntegerValue {
    IntegerValue::from_canonical_bytes_be(bytes).unwrap()
}

/// An attestation of two resource bounds.
pub(super) fn run_attestation() -> RunAttestation {
    serde_json::from_slice(br#"{"pass-memory":"1","entry-count":"2"}"#).unwrap()
}

/// One inline namespace entry examined under the revision of `incarnation`.
pub(super) fn inline_entry(
    namespace: &[u8],
    incarnation: &[u8],
) -> precision_claims::ExaminedNamespaceEntry {
    precision_claims::ExaminedNamespaceEntry::Inline(
        precision_claims::ExaminedNamespace::builder()
            .namespace(NamespaceId::new(InputIdentity::of_content(namespace)))
            .read_revision(revision(incarnation))
            .reads(ReadCertificate::new(Vec::new()))
            .references(Vec::new())
            .build(),
    )
}

fn revision(incarnation: &[u8]) -> precision_journal_model::AnalysisRevision {
    precision_journal_model::AnalysisRevision {
        canonical: precision_journal_model::Sequence::new(3),
        incarnation: InputIdentity::of_content(incarnation),
        derived: precision_journal_model::Sequence::new(4),
        view: InputIdentity::of_content(b"view"),
    }
}

/// A human decision resolving a conflict whose examined analysis holds `entries`, in strict namespace order.
pub(super) fn content_with_analysis(
    entries: Vec<precision_claims::ExaminedNamespaceEntry>,
) -> ClaimContent {
    let analysis = precision_claims::ExaminedAnalysis::builder()
        .revision(revision(b"store"))
        .namespaces(entries)
        .build();
    let decision = precision_claims::ClaimDecision::builder()
        .conflict("11".repeat(32).parse().unwrap())
        .predecessors(vec![
            precision_claims::ClaimId::from_digest([1; 32]),
            precision_claims::ClaimId::from_digest([2; 32]),
        ])
        .analysis(analysis)
        .build()
        .unwrap();
    ClaimContent::builder()
        .bounds(&ResourceBounds::default())
        .element(element(0x1000))
        .value(FactValue::Name {
            name: SymbolName::new("main").unwrap(),
            role: NameRole::Primary,
        })
        .source(SourceClass::HumanDecision)
        .producer(
            Producer::builder()
                .name(ProducerName::new("pdb-import").unwrap())
                .version(ProducerVersion::new("1.0.0").unwrap())
                .build(),
        )
        .attribution(attribution())
        .evidence(EvidenceClass::Exact)
        .decision(decision)
        .build()
        .unwrap()
}

/// The entries of the canonical analysis: two inline namespaces under the same incarnation.
pub(super) fn ordered_inline_entries() -> Vec<precision_claims::ExaminedNamespaceEntry> {
    let mut entries = vec![
        inline_entry(b"alpha", b"store"),
        inline_entry(b"beta", b"store"),
    ];
    entries.sort_by_key(precision_claims::ExaminedNamespaceEntry::namespace);
    entries
}

/// One referenced namespace entry: the stored evidence of `namespace`, named by its address.
pub(super) fn referenced_entry(
    namespace: &[u8],
    incarnation: &[u8],
) -> precision_claims::ExaminedNamespaceEntry {
    let digest = InputIdentity::of_content(b"evidence");
    precision_claims::ExaminedNamespaceEntry::Referenced(
        precision_claims::ExaminedNamespaceReference {
            namespace: NamespaceId::new(InputIdentity::of_content(namespace)),
            digest: precision_claims::EvidenceDigest::new(digest),
            realisation: precision_claims::RealisationDigest::new(digest),
            read_revision: revision(incarnation),
            address: precision_claims::EvidenceAddress::new(digest),
        },
    )
}
