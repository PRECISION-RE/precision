//! Streaming examined-analysis source: the canonical analysis projects its record; each refusal names its cause.

#![cfg(test)]
#![forbid(unsafe_code)]

use std::convert::Infallible;
use std::error::Error;
use std::ops::ControlFlow;

use precision_binary_model::{InputIdentity, StageAddress, VirtualAddress};
use precision_claims::{
    CrossReferenceKind, EvidenceAddress, EvidenceDigest, ExaminedAnalysis, ExaminedNamespace,
    ExaminedNamespaceEntry, ExaminedNamespaceReference, NamespaceId, NativeReference,
    ReadCertificate, ReadObservation, ReadSelector, RealisationDigest,
};
use precision_project_format::{
    ByteSink, CompareSink, CountSink, EmissionMode, ModelSourceError, SourceDocument, emit_scoped,
    encode_record,
};
use precision_resource_bounds::ResourceBounds;
use precision_resource_bounds::ScopedMemory;
use precision_wire_model::{Buffered, Projection, SourceModel, SourceShape, SourceShapeError};

#[path = "support/source_parity.rs"]
mod source_parity;
#[path = "support/source_reference.rs"]
mod source_reference;

#[path = "support/examined_analysis_fixture.rs"]
mod examined_analysis_fixture;
use examined_analysis_fixture::{entry, ordered_entries, revision};

/// Projects the constructed value of `text` as `Declared` and returns its canonical record emission.
fn projected_record<Declared: SourceModel>(text: &[u8]) -> Result<Vec<u8>, String> {
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let document = SourceDocument::parse(text, &memory).map_err(|error| format!("{error:?}"))?;
    let mut emitted = Vec::new();
    let outcome = document.with_model::<Declared, Infallible>(&mut |value| {
        let mut output = ByteSink::default();
        emit_scoped(value, EmissionMode::Record, &mut output).unwrap();
        emitted = output.into_bytes();
        Ok(ControlFlow::Continue(()))
    });
    assert_eq!(memory.retained_bytes(), 0);
    match outcome {
        Ok(Projection::Completed) => Ok(emitted),
        Ok(Projection::Stopped) => Err("projection stopped".to_owned()),
        Err(error) => Err(format!("{error:?}")),
    }
}

#[path = "support/owned_capacity.rs"]
mod owned_capacity;

#[test]
fn an_owned_analysis_keeps_its_namespaces_and_their_read_and_instruction_buffers() {
    let input = InputIdentity::of_content(b"native input");
    let address = StageAddress::RuntimeImage(VirtualAddress::new(0x1000));
    let observation = ReadObservation::builder()
        .selector(ReadSelector::Policy)
        .witness(input)
        .build();
    let reference = NativeReference::builder()
        .input(input)
        .instruction(VirtualAddress::new(0x1000))
        .source(address)
        .target(address)
        .kind(CrossReferenceKind::Call)
        .bytes(vec![0x90; 4])
        .build();
    let analysis = ExaminedAnalysis::builder()
        .revision(revision(b"store"))
        .namespaces(vec![ExaminedNamespaceEntry::Inline(
            ExaminedNamespace::builder()
                .namespace(NamespaceId::new(input))
                .read_revision(revision(b"store"))
                .reads(ReadCertificate::new(vec![observation]))
                .references(vec![reference])
                .build(),
        )])
        .build();
    let text = serde_json::to_string(&analysis).unwrap();
    for size in [
        size_of::<ExaminedNamespaceEntry>(),
        size_of::<ReadObservation>(),
        size_of::<NativeReference>(),
        size_of::<u8>(),
    ] {
        let request = (4, size as u64);
        owned_capacity::check_owned_capacity::<ExaminedAnalysis>(&text, request);
        owned_capacity::check_owned_capacity::<Buffered<ExaminedAnalysis>>(&text, request);
    }
}

#[test]
fn a_canonical_analysis_projects_the_record_of_the_analysis_it_owns() {
    let analysis = ExaminedAnalysis::builder()
        .revision(revision(b"store"))
        .namespaces(ordered_entries(b"store"))
        .build();
    let text = serde_json::to_string(&analysis).unwrap();
    assert_eq!(
        projected_record::<ExaminedAnalysis>(text.as_bytes()),
        Ok(encode_record(&analysis).unwrap())
    );
}

#[test]
fn examined_analysis_object_orders_preserve_both_codec_records() {
    let analysis = ExaminedAnalysis::builder()
        .revision(revision(b"store"))
        .namespaces(ordered_entries(b"store"))
        .build();
    let entries = serde_json::to_string(&ordered_entries(b"store")).unwrap();
    let revision = serde_json::to_string(&revision(b"store")).unwrap();
    let reordered = format!(r#"{{"namespaces":{entries},"revision":{revision}}}"#);
    for bytes in [
        serde_json::to_vec(&analysis).unwrap(),
        encode_record(&analysis).unwrap(),
        reordered.into_bytes(),
    ] {
        let modes = [EmissionMode::Record, EmissionMode::Identity];
        source_parity::parity::<ExaminedAnalysis>(&bytes, &modes);
        source_parity::parity_as::<Buffered<ExaminedAnalysis>, ExaminedAnalysis>(&bytes, &modes);
        source_parity::parity_as::<source_reference::Reference<ExaminedAnalysis>, ExaminedAnalysis>(
            &bytes, &modes,
        );
    }
}

#[test]
fn an_empty_namespace_sequence_is_refused_as_the_owned_validation_refuses_it() {
    let revision = serde_json::to_string(&revision(b"store")).unwrap();
    let text = format!(r#"{{"revision":{revision},"namespaces":[]}}"#);
    let refusal = projected_record::<ExaminedAnalysis>(text.as_bytes()).unwrap_err();
    assert!(
        refusal.contains("EmptyNamespaces"),
        "an empty analysis is refused, got {refusal}"
    );
}

#[test]
fn a_repeated_namespace_is_refused_as_out_of_strict_order() {
    let repeated = vec![entry(b"alpha", b"store"), entry(b"alpha", b"store")];
    let entries = serde_json::to_string(&repeated).unwrap();
    let revision = serde_json::to_string(&revision(b"store")).unwrap();
    let text = format!(r#"{{"revision":{revision},"namespaces":{entries}}}"#);
    let refusal = projected_record::<ExaminedAnalysis>(text.as_bytes()).unwrap_err();
    assert!(
        refusal.contains("NamespaceOrder"),
        "a repeated namespace is refused, got {refusal}"
    );
}

#[test]
fn an_entry_from_another_incarnation_is_refused() {
    let foreign = vec![entry(b"alpha", b"store"), entry(b"beta", b"other")];
    let entries = serde_json::to_string(&foreign).unwrap();
    let revision = serde_json::to_string(&revision(b"store")).unwrap();
    let text = format!(r#"{{"revision":{revision},"namespaces":{entries}}}"#);
    let refusal = projected_record::<ExaminedAnalysis>(text.as_bytes()).unwrap_err();
    assert!(
        refusal.contains("IncarnationMismatch"),
        "a foreign incarnation is refused, got {refusal}"
    );
}

#[test]
fn inline_examined_evidence_projects_without_retaining_instruction_bytes() {
    let input = InputIdentity::of_content(b"native input");
    let address = StageAddress::RuntimeImage(VirtualAddress::new(0x1000));
    let reference = NativeReference::builder()
        .input(input)
        .instruction(VirtualAddress::new(0x1000))
        .source(address)
        .target(address)
        .kind(CrossReferenceKind::Call)
        .bytes(vec![127; 65_536])
        .build();
    let analysis = ExaminedAnalysis::builder()
        .revision(revision(b"store"))
        .namespaces(vec![ExaminedNamespaceEntry::Inline(
            ExaminedNamespace::builder()
                .namespace(NamespaceId::new(input))
                .read_revision(revision(b"store"))
                .reads(ReadCertificate::new(Vec::new()))
                .references(vec![reference])
                .build(),
        )])
        .build();
    let bytes = serde_json::to_vec(&analysis).unwrap();
    let expected = encode_record(&analysis).unwrap();
    drop(analysis);
    assert_large_examined_source::<ExaminedAnalysis>(&bytes, &expected);
    assert_large_examined_source::<Buffered<ExaminedAnalysis>>(&bytes, &expected);
    assert_large_examined_source::<source_reference::Reference<ExaminedAnalysis>>(
        &bytes, &expected,
    );
}

fn assert_large_examined_source<T: SourceModel>(bytes: &[u8], expected: &[u8]) {
    let bounds = ResourceBounds::builder().pass_memory_bytes(16384).build();
    let memory = ScopedMemory::new(&bounds);
    let sibling = memory.reserve(32).unwrap();
    let measured = allocation_counter::measure(|| {
        let document = SourceDocument::parse(bytes, &memory).unwrap();
        for mode in [EmissionMode::Record, EmissionMode::Identity] {
            let mut emission_failure = None;
            let outcome = document.with_model::<T, Infallible>(&mut |value| {
                let mut output = CountSink::default();
                if let Err(error) = emit_scoped(value, mode, &mut output) {
                    emission_failure = Some(error);
                    return Ok(ControlFlow::Break(()));
                }
                assert_eq!(output.count(), expected.len() as u64);
                let mut compared = CompareSink::new(expected);
                if let Err(error) = emit_scoped(value, mode, &mut compared) {
                    emission_failure = Some(error);
                    return Ok(ControlFlow::Break(()));
                }
                compared.finish().unwrap();
                Ok(ControlFlow::Continue(()))
            });
            if let Some(error) = emission_failure {
                panic!("emission failed: {error:?}; enclosing projection: {outcome:?}");
            }
            assert_eq!(outcome.unwrap(), Projection::Completed);
        }
    });
    assert!(measured.bytes_max <= 4096 - 32, "{measured:?}");
    eprintln!(
        "examined_analysis_source_bytes={} heap_peak_bytes={}",
        bytes.len(),
        measured.bytes_max
    );
    assert_eq!(memory.retained_bytes(), 32);
    drop(sibling);
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn named_and_positional_inline_and_referenced_entries_keep_their_actual_execution_scope() {
    let inline = entry(b"inline", b"store");
    let reference = ExaminedNamespaceEntry::Referenced(
        ExaminedNamespaceReference::builder()
            .namespace(NamespaceId::new(InputIdentity::of_content(b"reference")))
            .digest(EvidenceDigest::new(InputIdentity::of_content(b"digest")))
            .realisation(RealisationDigest::new(InputIdentity::of_content(
                b"realisation",
            )))
            .read_revision(revision(b"store"))
            .address(EvidenceAddress::new(InputIdentity::of_content(b"address")))
            .build(),
    );
    let modes = [EmissionMode::Record, EmissionMode::Identity];
    for value in [&inline, &reference] {
        let object = serde_json::to_vec(value).unwrap();
        let positional = match value {
            ExaminedNamespaceEntry::Inline(value) => serde_json::json!([
                value.namespace,
                value.read_revision,
                value.reads,
                value.references,
            ]),
            ExaminedNamespaceEntry::Referenced(value) => serde_json::json!([
                value.namespace,
                value.digest,
                value.realisation,
                value.read_revision,
                value.address,
            ]),
        };
        let positional = serde_json::to_vec(&positional).unwrap();
        for bytes in [&object, &positional] {
            source_parity::parity::<ExaminedNamespaceEntry>(bytes, &modes);
            source_parity::parity_as::<Buffered<ExaminedNamespaceEntry>, ExaminedNamespaceEntry>(
                bytes, &modes,
            );
            source_parity::parity_as::<
                source_reference::Reference<ExaminedNamespaceEntry>,
                ExaminedNamespaceEntry,
            >(bytes, &modes);
            let text = format!(
                r#"{{"revision":{},"namespaces":[{}]}}"#,
                serde_json::to_string(&revision(b"store")).unwrap(),
                std::str::from_utf8(bytes).unwrap()
            );
            source_parity::parity::<ExaminedAnalysis>(text.as_bytes(), &modes);
        }
    }
}

#[test]
fn rejecting_both_namespace_shapes_needs_no_heap_for_the_pair() {
    use precision_wire_model::{ModelOperation, SourceConstruction, SourceContext, SourceNode};

    type EntryError = <ExaminedNamespaceEntry as SourceModel>::Error;
    let account = owned_capacity::OneShotCapacity::new((1, u64::MAX), true);
    let context = SourceContext::charged(&account);
    let sibling = context.reserve(1, 31).unwrap();
    let operation = ModelOperation::raw(&context);
    let mut failure = None;
    let measured = allocation_counter::measure(|| {
        failure = Some(
            ExaminedNamespaceEntry::construct_direct(&operation, SourceNode::Null).unwrap_err(),
        );
    });
    let Some(EntryError::Neither { inline, reference }) = failure else {
        panic!("both original conversion errors must reach the caller");
    };
    assert_eq!(measured.count_total, 0, "{measured:?}");
    assert!(matches!(
        inline,
        precision_wire_model::ObjectModelError::Shape(_)
    ));
    assert!(matches!(
        reference,
        precision_wire_model::ObjectModelError::Shape(_)
    ));
    assert_eq!(account.total.get(), 31);
    drop(sibling);
    assert_eq!(account.total.get(), 0);
}

#[test]
fn failed_untagged_forms_retain_both_original_typed_shape_causes() {
    type EntryError = <ExaminedNamespaceEntry as SourceModel>::Error;
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let document = SourceDocument::parse(b"null", &memory).unwrap();
    let failure = document
        .with_model::<ExaminedNamespaceEntry, Infallible>(&mut |_| {
            panic!("refused entry reached its visitor")
        })
        .unwrap_err();
    let ModelSourceError::Domain {
        source: EntryError::Neither { inline, reference },
    } = failure
    else {
        panic!("original first-success refusal required: {failure:?}");
    };
    for error in [&inline as &dyn Error, &reference as &dyn Error] {
        let mut cause = error;
        let mut shape = None;
        loop {
            if let Some(found) = cause.downcast_ref::<SourceShapeError>() {
                shape = Some(found);
            }
            let Some(source) = cause.source() else {
                break;
            };
            cause = source;
        }
        assert!(
            matches!(
                shape,
                Some(SourceShapeError::MismatchChoices {
                    expected,
                    found: SourceShape::Null,
                }) if *expected == [SourceShape::Object, SourceShape::Sequence]
            ),
            "{error:?}"
        );
    }
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn examined_analysis_delivery_stops_once_and_preserves_unwind_and_caller_causes() {
    let analysis = ExaminedAnalysis::builder()
        .revision(revision(b"store"))
        .namespaces(ordered_entries(b"store"))
        .build();
    let bytes = serde_json::to_vec(&analysis).unwrap();
    assert_examined_delivery::<ExaminedAnalysis>(&bytes);
    assert_examined_delivery::<Buffered<ExaminedAnalysis>>(&bytes);
    assert_examined_delivery::<source_reference::Reference<ExaminedAnalysis>>(&bytes);
}

fn assert_examined_delivery<T: SourceModel>(bytes: &[u8]) {
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let sibling = memory.reserve(32).unwrap();
    let document = SourceDocument::parse(bytes, &memory).unwrap();
    let mut calls = 0;
    assert_eq!(
        document
            .with_model::<T, Infallible>(&mut |_| {
                calls += 1;
                Ok(ControlFlow::Break(()))
            })
            .unwrap(),
        Projection::Stopped
    );
    assert_eq!(calls, 1);
    assert_eq!(memory.retained_bytes(), 32);
    let failure = document
        .with_model::<T, std::io::Error>(&mut |_| {
            Err(std::io::Error::from(std::io::ErrorKind::WouldBlock))
        })
        .unwrap_err();
    let ModelSourceError::Visitor { source } = failure else {
        panic!("original caller cause required: {failure:?}");
    };
    assert_eq!(source.kind(), std::io::ErrorKind::WouldBlock);
    assert_eq!(memory.retained_bytes(), 32);
    let unwind = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _ = document.with_model::<T, Infallible>(&mut |_| panic!("examined analysis unwind"));
    }));
    assert!(unwind.is_err());
    assert_eq!(memory.retained_bytes(), 32);
    drop(sibling);
    assert_eq!(memory.retained_bytes(), 0);
}
