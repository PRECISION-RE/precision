//! Stack gate of the six stored-bytes roots (P2 gate 8): one completed execution per root, on a thread of the
//! calibrated gate stack, with the deepest accepted model path of the root built from the real root type.
//!
//! The execution runs the validation the product runs, then what it does at its deepest: the success projection and its
//! emission (count, hash, compare and write, in the record and identity modes), the refusal raised at the deepest
//! level, a visitor that panics and unwinds from the deepest level, the drop of the deepest constructed value, and
//! discarded content nested 10000 levels. Probes of the native stack address stay as diagnostics; the proof is that
//! the execution completes on a stack whose honoured size was calibrated first.
//!
//! # Derived model depth (G8.1)
//!
//! Depth counts the nesting of objects and sequences of the wire form, which is the nesting of the model passes
//! that construct and traverse it. Every root's path was derived from its declaration graph, and the fixture of the
//! root is built to it and measured with [`wire_depth`]:
//!
//! - namespace evidence, 8: evidence, qualification, refusals, refusal (internal tag), decode cause (external tag),
//!   encoding cause (external tag), its fields, the span record.
//! - claim content, 11: content, decision, analysis, namespaces, the inline entry, the read certificate, the
//!   observation, its selector, the fact key, the element, the stage address. The examined evidence path is the
//!   deepest; the references of an entry and every fact value arm end above it (arms are measured below).
//! - stored claim, 12: the claim around the content.
//! - selected analysis set, 4: set, selection, request, producer.
//! - integer value, 1 and run attestation, 1: flat.
//!
//! No declaration on these paths holds itself: the model crates have no boxed or self-sequenced member, so the
//! depth is finite and no cap or iterative closure is needed.

#![forbid(unsafe_code)]
#![expect(
    clippy::unwrap_used,
    reason = "the fixture values are valid by construction"
)]

#[path = "support/gate_stack.rs"]
mod gate_stack;

use std::collections::BTreeSet;
use std::convert::Infallible;
use std::ops::ControlFlow;
use std::panic::{AssertUnwindSafe, catch_unwind};

use gate_stack::{gate_calibration, on_calibrated_stack, stack_address};
use precision_attribution::{AttributionRecord, AuthorName, ClientName, TrackingLevel};
use precision_binary_model::{
    ByteCount, DecodeError, InputIdentity, InstructionByteSpan, InstructionEncodingError,
    InstructionLength, StageAddress, StageRange, VirtualAddress,
};
use precision_claims::{
    AnalysisRequest, Claim, ClaimContent, ClaimDecision, ClaimId, CommentText, CrossReference,
    CrossReferenceKind, Element, EvidenceClass, ExaminedAnalysis, ExaminedNamespace,
    ExaminedNamespaceEntry, FactKey, FactKind, FactValue, FunctionBody, Membership, NameRole,
    NamespaceEvidence, NamespaceId, NativeQualification, NativeQualificationRefusal, Producer,
    ProducerName, ProducerVersion, ReadCertificate, ReadObservation, ReadSelector,
    ReferenceAssertion, ReturnBehavior, SelectedAnalysis, SelectedAnalysisSet, SetAssertion,
    SetExtent, SourceClass, SwitchEntryEncoding, SwitchLayout, SymbolName,
};
use precision_project_format::{
    ByteSink, CompareSink, CountSink, EmissionMode, HashSink, SourceDocument, decode_record,
    emit_scoped, encode_identity, encode_record, validate_stored_root,
};
use precision_resource_bounds::ScopedMemory;
use precision_resource_bounds::{ResourceBounds, RunAttestation};
use precision_types::IntegerValue;
use precision_wire_model::{Projection, SourceModel, WireNode, WireValue};
use serde::Serialize;
use serde::de::DeserializeOwned;

/// Nesting of the content discarded by the unknown member of the discarded-content cases: far above the schema
/// depth of any root and above serde's own recursion limit, so only the grammar's heap stack can hold it.
const DISCARDED_DEPTH: usize = 10_000;

/// Nesting of the shallow discarded-content case.
const SHALLOW_DISCARDED_DEPTH: usize = 1;

/// Nesting the buffered source admits for content it holds: the recursion limit of the serde oracle it mirrors.
/// Content past it is a typed refusal, never a native recursion.
const BUFFERED_DEPTH_LIMIT: usize = 128;

/// Bytes of the integer fixture.
const INTEGER_BYTES: usize = 64;

// ---------------------------------------------------------------------------------------------------------------
// Model depth meter (G8.1)
// ---------------------------------------------------------------------------------------------------------------

fn node_depth(node: WireNode<'_>) -> usize {
    let mut deepest = 0;
    match node {
        WireNode::Sequence(sequence) => {
            let _ = sequence.visit_elements(&mut |child| {
                deepest = deepest.max(node_depth(child));
                ControlFlow::Continue(())
            });
        }
        WireNode::Object(object) => {
            let _ = object.visit_members(&mut |_, child| {
                deepest = deepest.max(node_depth(child));
                ControlFlow::Continue(())
            });
        }
        _ => return 0,
    }
    1 + deepest
}

/// Nesting of the objects and sequences of the wire form of `value`.
fn wire_depth(value: &dyn WireValue) -> usize {
    let mut depth = 0;
    let _ = value.visit_root(&mut |node| {
        depth = node_depth(node);
        ControlFlow::Break(())
    });
    depth
}

// ---------------------------------------------------------------------------------------------------------------
// Fixtures: the deepest accepted path of each root, built from the real root type
// ---------------------------------------------------------------------------------------------------------------

fn input() -> InputIdentity {
    InputIdentity::of_content(b"input")
}

fn element(address: u64) -> Element {
    Element::new(
        InputIdentity::of_content(b"image"),
        StageAddress::RuntimeImage(VirtualAddress::new(address)),
    )
}

fn fact_key(address: u64) -> FactKey {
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

fn producer() -> Producer {
    Producer::builder()
        .name(ProducerName::new("stack-gate-fixture").unwrap())
        .version(ProducerVersion::new("1.0.0").unwrap())
        .build()
}

fn revision() -> precision_journal_model::AnalysisRevision {
    precision_journal_model::AnalysisRevision {
        canonical: precision_journal_model::Sequence::new(3),
        incarnation: InputIdentity::of_content(b"store"),
        derived: precision_journal_model::Sequence::new(4),
        view: InputIdentity::of_content(b"view"),
    }
}

/// An observation whose selector names a fact: the read path of the examined evidence.
fn fact_read() -> ReadCertificate {
    ReadCertificate::new(vec![
        ReadObservation::builder()
            .selector(ReadSelector::Fact {
                fact: fact_key(0x40),
            })
            .witness(InputIdentity::of_content(b"fact"))
            .build(),
    ])
}

/// Evidence whose refusal carries the decode cause with its encoding cause and span.
fn deepest_evidence() -> NamespaceEvidence {
    let span = InstructionByteSpan::builder()
        .offset(ByteCount::new(0))
        .length(ByteCount::new(2))
        .build()
        .unwrap();
    let refusal = NativeQualificationRefusal::Decode {
        address: VirtualAddress::new(1),
        source: DecodeError::Encoding(InstructionEncodingError::OutsideInstruction {
            span,
            instruction: InstructionLength::new(1).unwrap(),
        }),
    };
    NamespaceEvidence {
        namespace: NamespaceId::new(input()),
        reads: fact_read(),
        qualification: NativeQualification {
            references: Vec::new(),
            return_reads: vec![VirtualAddress::new(1)],
            return_queries: Vec::new(),
            mapping: input(),
            refusals: vec![refusal],
        },
    }
}

fn content_of(value: FactValue, decision: Option<ClaimDecision>) -> ClaimContent {
    ClaimContent::builder()
        .bounds(&ResourceBounds::default())
        .element(element(0x1000))
        .value(value)
        .source(if decision.is_some() {
            SourceClass::HumanDecision
        } else {
            SourceClass::DebugInformation
        })
        .producer(producer())
        .attribution(attribution())
        .evidence(EvidenceClass::Exact)
        .maybe_decision(decision)
        .build()
        .unwrap()
}

fn name_value() -> FactValue {
    FactValue::Name {
        name: SymbolName::new("main").unwrap(),
        role: NameRole::Primary,
    }
}

/// Content whose decision examines an inline namespace that read a fact: the deepest path of the claim roots.
fn deepest_content() -> ClaimContent {
    let entry = ExaminedNamespaceEntry::Inline(
        ExaminedNamespace::builder()
            .namespace(NamespaceId::new(InputIdentity::of_content(b"alpha")))
            .read_revision(revision())
            .reads(fact_read())
            .references(Vec::new())
            .build(),
    );
    let analysis = ExaminedAnalysis::builder()
        .revision(revision())
        .namespaces(vec![entry])
        .build();
    let decision = ClaimDecision::builder()
        .conflict("11".repeat(32).parse().unwrap())
        .predecessors(vec![
            ClaimId::from_digest([1; 32]),
            ClaimId::from_digest([2; 32]),
        ])
        .analysis(analysis)
        .build()
        .unwrap();
    content_of(name_value(), Some(decision))
}

fn selection() -> SelectedAnalysis {
    SelectedAnalysis::builder()
        .namespace(NamespaceId::new(InputIdentity::of_content(b"recipe")))
        .request(
            AnalysisRequest::builder()
                .input(InputIdentity::of_content(b"original binary"))
                .producer(producer())
                .additional_entries(vec![VirtualAddress::new(16)])
                .minimum_string_characters(4)
                .build(),
        )
        .selected_by(attribution())
        .build()
}

// ---------------------------------------------------------------------------------------------------------------
// The completed run of one root
// ---------------------------------------------------------------------------------------------------------------

thread_local! {
    /// Lowest stack address a visitor callback reached on this thread; `usize::MAX` before any callback.
    static DEEPEST_CALLBACK: std::cell::Cell<usize> = const { std::cell::Cell::new(usize::MAX) };
}

/// Records the depth of a callback: a diagnostic of the native stack, not a proof.
fn observe_callback_depth() {
    let here = stack_address();
    DEEPEST_CALLBACK.with(|deepest| deepest.set(deepest.get().min(here)));
}

/// What a stored root is expected to emit, in each mode, from its owned value.
struct Emitted {
    record: Vec<u8>,
    identity: Vec<u8>,
}

/// Child-process phase receipt for locating native stack failures.
#[expect(
    clippy::print_stderr,
    reason = "the child test reports the phase of a native stack failure"
)]
fn gate_diagnostic(message: std::fmt::Arguments<'_>) {
    eprintln!("{message}");
}

/// Emits `value` into every sink in `mode` and checks each agrees with the owned codec's `expected` bytes.
fn check_emission(value: &dyn WireValue, mode: EmissionMode, expected: &[u8]) {
    gate_diagnostic(format_args!("GATE sink=count mode={mode:?}"));
    let mut count = CountSink::default();
    emit_scoped(value, mode, &mut count).unwrap();
    assert_eq!(count.count(), u64::try_from(expected.len()).unwrap());
    gate_diagnostic(format_args!("GATE sink=hash mode={mode:?}"));
    let mut hash = HashSink::new();
    emit_scoped(value, mode, &mut hash).unwrap();
    assert_eq!(hash.finish(), InputIdentity::of_content(expected));
    gate_diagnostic(format_args!("GATE sink=compare mode={mode:?}"));
    let mut compare = CompareSink::new(expected);
    emit_scoped(value, mode, &mut compare).unwrap();
    compare.finish().unwrap();
    gate_diagnostic(format_args!("GATE sink=write mode={mode:?}"));
    let mut write = ByteSink::default();
    emit_scoped(value, mode, &mut write).unwrap();
    assert_eq!(write.into_bytes(), expected);
}

/// Projects `text` as `Declared` and emits the projected value in both modes.
fn project_emitting<Declared: SourceModel>(
    text: &[u8],
    emitted: &Emitted,
) -> Result<Projection, String> {
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let document = SourceDocument::parse(text, &memory).map_err(|error| format!("{error:?}"))?;
    document
        .with_model::<Declared, Infallible>(&mut |value| {
            gate_diagnostic(format_args!(
                "GATE callback-enter model={} domain_bytes={}",
                std::any::type_name::<Declared>(),
                size_of::<Declared::Error>()
            ));
            observe_callback_depth();
            check_emission(value, EmissionMode::Record, &emitted.record);
            check_emission(value, EmissionMode::Identity, &emitted.identity);
            Ok(ControlFlow::Continue(()))
        })
        .map_err(|error| format!("{error:?}"))
}

/// Whether the stored-bytes validation accepts `record` as `Declared`.
fn validates<Declared: SourceModel>(record: &[u8]) -> bool {
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    matches!(
        validate_stored_root::<Declared, _>(record, EmissionMode::Record, &memory),
        Ok(ControlFlow::Continue(()))
    )
}

/// Projects `text` as `Declared` and describes the refusal when there is one, dropping the refusal.
fn project_refused<Declared: SourceModel>(text: &[u8]) -> Option<String> {
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let document = match SourceDocument::parse(text, &memory) {
        Ok(document) => document,
        Err(error) => return Some(format!("{error:?}")),
    };
    document
        .with_model::<Declared, Infallible>(&mut |_| Ok(ControlFlow::Continue(())))
        .err()
        .map(|error| format!("{error:?}"))
}

/// Projects `text` as `Declared` with a visitor that panics, and reports whether the panic unwound to the caller.
fn project_unwinding<Declared: SourceModel>(text: &[u8]) -> bool {
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let Ok(document) = SourceDocument::parse(text, &memory) else {
        return false;
    };
    catch_unwind(AssertUnwindSafe(|| {
        let _ = document.with_model::<Declared, Infallible>(&mut |_| -> Result<
            ControlFlow<()>,
            Infallible,
        > {
            std::panic::resume_unwind(Box::new("the visitor unwinds after delivery"))
        });
    }))
    .is_err()
}

/// Decodes the owned deepest value from its record, measures its depth, and drops it.
fn drop_deepest<Declared: Serialize + DeserializeOwned + WireValue>(record: &[u8]) -> usize {
    let owned: Declared = decode_record(record).unwrap();
    let depth = wire_depth(&owned);
    drop(owned);
    depth
}

type Projecting = fn(&[u8], &Emitted) -> Result<Projection, String>;

/// One stored root: its deepest fixture, the text derived from it, and the operations over its type.
struct Root {
    name: &'static str,
    /// Derived nesting of the deepest accepted path, see the module documentation.
    levels: usize,
    valid: Vec<u8>,
    emitted: Emitted,
    /// The valid text with its deepest leaf made invalid: `(leaf, invalid leaf)` replaces one occurrence.
    leaf: (&'static str, &'static str),
    /// Where discarded content is inserted, and what precedes it: `(anchor, member prefix)`.
    discarded_at: (&'static str, &'static str),
    /// Whether the declaration the discarded content is inside accepts an unknown member below the buffered depth.
    discarded_accepted: bool,
    validate: fn(&[u8]) -> bool,
    project: Projecting,
    refused: fn(&[u8]) -> Option<String>,
    unwinds: fn(&[u8]) -> bool,
    drops: fn(&[u8]) -> usize,
}

fn root<Declared>(
    name: &'static str,
    levels: usize,
    owned: &Declared,
    leaf: (&'static str, &'static str),
    discarded_at: (&'static str, &'static str),
    discarded_accepted: bool,
) -> Root
where
    Declared: SourceModel + Serialize + DeserializeOwned + WireValue,
{
    Root {
        name,
        levels,
        valid: serde_json::to_vec(owned).unwrap(),
        emitted: Emitted {
            record: encode_record(owned).unwrap(),
            identity: encode_identity(owned).unwrap(),
        },
        leaf,
        discarded_at,
        discarded_accepted,
        validate: validates::<Declared>,
        project: project_emitting::<Declared>,
        refused: project_refused::<Declared>,
        unwinds: project_unwinding::<Declared>,
        drops: drop_deepest::<Declared>,
    }
}

fn roots() -> Vec<Root> {
    let content = deepest_content();
    let claim = Claim::new(deepest_content());
    let integer = IntegerValue::from_canonical_bytes_be(&[127; INTEGER_BYTES]).unwrap();
    let set = SelectedAnalysisSet::new(vec![selection()]).unwrap();
    let attestation: RunAttestation =
        serde_json::from_slice(br#"{"pass-memory":"1","entry-count":"2"}"#).unwrap();
    vec![
        root(
            "namespace evidence",
            8,
            &deepest_evidence(),
            (r#""length":"2""#, r#""length":"x""#),
            (r#""span":{"#, r#""unknown":"#),
            true,
        ),
        root(
            "claim content",
            11,
            &content,
            (r#""address":"64""#, r#""address":"x""#),
            ("{", r#""unknown":"#),
            false,
        ),
        root(
            "stored claim",
            12,
            &claim,
            (r#""address":"64""#, r#""address":"x""#),
            ("{", r#""unknown":"#),
            false,
        ),
        root(
            "selected analysis set",
            4,
            &set,
            (r#""16""#, r#""x""#),
            ("[{", r#""unknown":"#),
            false,
        ),
        root(
            "integer value",
            1,
            &integer,
            ("[127,", "[300,"),
            ("[", ""),
            false,
        ),
        root(
            "run attestation",
            1,
            &attestation,
            (r#""pass-memory":"1""#, r#""pass-memory":"x""#),
            ("{", r#""unknown":"#),
            false,
        ),
    ]
}

/// `depth` arrays nested around one number, as the value of a member.
fn nested(depth: usize) -> String {
    format!("{}0{}", "[".repeat(depth), "]".repeat(depth))
}

/// The valid text with one unknown member (or element) holding `depth` levels of content.
fn with_discarded(root: &Root, depth: usize) -> Vec<u8> {
    let text = String::from_utf8(root.valid.clone()).unwrap();
    let (anchor, prefix) = root.discarded_at;
    let at = text.find(anchor).unwrap() + anchor.len();
    let (head, tail) = text.split_at(at);
    format!("{head}{prefix}{},{tail}", nested(depth)).into_bytes()
}

/// The valid text with its deepest leaf made invalid.
fn with_refused_leaf(root: &Root) -> Vec<u8> {
    let text = String::from_utf8(root.valid.clone()).unwrap();
    let (leaf, invalid) = root.leaf;
    assert_eq!(
        text.matches(leaf).count(),
        1,
        "{}: the deepest leaf is spelled once",
        root.name
    );
    text.replacen(leaf, invalid, 1).into_bytes()
}

/// Collect each phase's peak requested heap on the same thread that has the calibrated stack.
/// Fixtures and the diagnostics at the phase boundaries stay outside this interval.
fn measure_phase(root: &Root, phase: &str, input: &[u8], run: impl FnOnce()) {
    gate_diagnostic(format_args!("GATE root={} phase={phase}", root.name));
    let measured = allocation_counter::measure(run);
    gate_diagnostic(format_args!(
        "GATE measured root={:?} phase={phase} input_bytes={} heap_peak_bytes={}",
        root.name,
        input.len(),
        measured.bytes_max,
    ));
}

/// The completed execution of one root on the current thread.
fn complete_run(root: &Root, discarded: usize) {
    let record = &root.emitted.record;
    measure_phase(root, "validation", record, || {
        assert!(
            (root.validate)(record),
            "{} validates its stored record",
            root.name
        );
    });
    measure_phase(root, "projection", &root.valid, || {
        assert_eq!(
            (root.project)(&root.valid, &root.emitted),
            Ok(Projection::Completed),
            "{} projects and emits its record and identity",
            root.name
        );
    });
    let invalid = with_refused_leaf(root);
    measure_phase(root, "refusal", &invalid, || {
        assert!(
            (root.refused)(&invalid).is_some(),
            "{} refuses its invalid deepest leaf",
            root.name
        );
    });
    measure_phase(root, "unwind", &root.valid, || {
        assert!(
            (root.unwinds)(&root.valid),
            "{} unwinds a panicking visitor",
            root.name
        );
    });
    measure_phase(root, "drop", record, || {
        assert_eq!(
            (root.drops)(record),
            root.levels,
            "{} drops the deepest value it derived",
            root.name
        );
    });
    drop(invalid);
    let content = with_discarded(root, discarded);
    measure_phase(root, "discarded", &content, || {
        let refusal = (root.refused)(&content);
        let admitted = root.discarded_accepted && discarded + root.levels < BUFFERED_DEPTH_LIMIT;
        assert_eq!(
            refusal.is_none(),
            admitted,
            "{} discarded content of depth {discarded}: {refusal:?}",
            root.name,
        );
        if root.discarded_accepted && !admitted {
            assert!(
                refusal.is_some_and(|error| error.contains("BufferedDepth")),
                "{} refuses content past the buffered depth by its typed refusal",
                root.name
            );
        }
    });
}

#[test]
fn the_fixture_of_every_root_reaches_the_derived_depth() {
    for root in roots() {
        assert_eq!(
            (root.drops)(&root.emitted.record),
            root.levels,
            "{}: the fixture reaches the depth derived for its deepest path",
            root.name
        );
    }
}

#[test]
fn no_fact_value_arm_nests_deeper_than_the_decision_path_of_the_content() {
    let stage = |address: u64| StageAddress::RuntimeImage(VirtualAddress::new(address));
    let layout = SwitchLayout::builder()
        .storage(StageRange::new(stage(0x100), 16).unwrap())
        .entry_size(ByteCount::new(4))
        .encoding(SwitchEntryEncoding::Relative { base: stage(0x80) })
        .build()
        .unwrap();
    let arms = [
        name_value(),
        FactValue::Comment {
            text: CommentText::new("entry").unwrap(),
        },
        FactValue::NoReturn {
            behavior: ReturnBehavior::DoesNotReturn,
        },
        FactValue::SwitchLayout { layout },
        FactValue::FunctionBoundaries {
            body: FunctionBody::new(vec![StageRange::new(stage(0x100), 16).unwrap()]).unwrap(),
        },
        FactValue::SwitchTargets {
            targets: SetAssertion::builder()
                .members(BTreeSet::from([stage(0x200)]))
                .extent(SetExtent::Open)
                .build(),
        },
        FactValue::CrossReferences {
            assertion: ReferenceAssertion::builder()
                .reference(
                    CrossReference::builder()
                        .target(stage(0x300))
                        .kind(CrossReferenceKind::Call)
                        .build(),
                )
                .membership(Membership::Included)
                .build(),
        },
    ];
    let decision_path = wire_depth(&deepest_content());
    for arm in &arms {
        let depth = 1 + wire_depth(arm);
        eprintln!(
            "FACT VALUE arm {:?} nests {depth} levels in the content",
            arm.kind()
        );
        assert!(
            depth < decision_path,
            "{:?} nests below the decision path of the content",
            arm.kind()
        );
    }
}

#[test]
fn every_stored_root_completes_its_deepest_execution_on_the_calibrated_stack() {
    let roots = roots();
    on_calibrated_stack(
        "every_stored_root_completes_its_deepest_execution_on_the_calibrated_stack",
        move || {
            let entry = stack_address();
            let mut deepest = 0;
            for root in &roots {
                DEEPEST_CALLBACK.with(|address| address.set(usize::MAX));
                complete_run(root, DISCARDED_DEPTH);
                let callback = DEEPEST_CALLBACK.with(std::cell::Cell::get);
                assert_ne!(callback, usize::MAX, "{} visited its value", root.name);
                let consumed = entry.saturating_sub(callback);
                deepest = deepest.max(consumed);
                eprintln!("GATE root={:?} visitor_stack_bytes={consumed}", root.name);
            }
            eprintln!("GATE deepest visitor callback consumed {deepest} bytes of the gate stack");
        },
    );
}

#[test]
fn the_discarded_content_depth_does_not_change_what_the_calibrated_stack_holds() {
    let roots = roots();
    on_calibrated_stack(
        "the_discarded_content_depth_does_not_change_what_the_calibrated_stack_holds",
        move || {
            for root in &roots {
                complete_run(root, SHALLOW_DISCARDED_DEPTH);
                complete_run(root, DISCARDED_DEPTH);
            }
        },
    );
}

#[test]
fn the_gate_stack_is_honoured_as_the_derivation_says() {
    let calibration = gate_calibration();
    eprintln!(
        "GATE stack requested {}, usable {}, burner completed to {} and overflowed from {}, entry frames {}",
        calibration.requested,
        calibration.usable,
        calibration.largest_completed,
        calibration.smallest_overflowed,
        calibration.entry_frames()
    );
    assert!(
        calibration.holds(),
        "a burner completes below the usable size and overflows above it: {calibration:?}"
    );
    // Windows takes a guard page and the runtime's reserve from the request; elsewhere they lie outside it.
    assert_eq!(
        calibration.usable < calibration.requested,
        cfg!(windows),
        "{calibration:?}"
    );
}
