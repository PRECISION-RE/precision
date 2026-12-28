//! Read certificate source: the canonical wire form projects the record of the certificate that owns it.

#![cfg(test)]
#![forbid(unsafe_code)]

use std::convert::Infallible;
use std::error::Error;
use std::ops::ControlFlow;

use precision_binary_model::{InputIdentity, InputIdentitySourceError};
use precision_claims::{ReadCertificate, ReadObservation, ReadSelector};
use precision_project_format::{
    ByteSink, CompareSink, CountSink, EmissionMode, SourceDocument, emit_scoped, encode_record,
};
use precision_resource_bounds::ResourceBounds;
use precision_resource_bounds::ScopedMemory;
use precision_wire_model::{
    Buffered, CanonicalSequenceError, Projection, SourceModel, SourceShape, SourceShapeError,
};
use precision_wire_model_derive::{WireModel, WireSource};
use serde::{Deserialize, Serialize};

#[path = "support/recording_admission.rs"]
mod recording_admission;
#[path = "support/source_parity.rs"]
mod source_parity;
#[path = "support/source_reference.rs"]
mod source_reference;

/// Projects validated `text` as `Declared` and returns its canonical record emission.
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

fn observation(selector: ReadSelector, witness: &[u8]) -> ReadObservation {
    ReadObservation::builder()
        .selector(selector)
        .witness(InputIdentity::of_content(witness))
        .build()
}

fn observations() -> Vec<ReadObservation> {
    vec![
        observation(ReadSelector::Policy, b"c"),
        observation(ReadSelector::Selection, b"b"),
        observation(ReadSelector::Policy, b"a"),
    ]
}

#[path = "support/owned_capacity.rs"]
mod owned_capacity;

#[test]
fn the_owned_certificate_retains_its_original_observation_grant() {
    let certificate = ReadCertificate::new(observations());
    let text = serde_json::to_string(&certificate).unwrap();
    let request = (4, size_of::<ReadObservation>() as u64);
    owned_capacity::check_owned_capacity::<ReadCertificate>(&text, request);
    owned_capacity::check_owned_capacity::<Buffered<ReadCertificate>>(&text, request);
}

#[test]
fn a_canonical_certificate_projects_the_record_of_the_certificate_it_owns() {
    let certificate = ReadCertificate::new(observations());
    let text = serde_json::to_string(&certificate).unwrap();
    assert_eq!(
        projected_record::<ReadCertificate>(text.as_bytes()),
        Ok(encode_record(&certificate).unwrap())
    );
}

#[test]
fn an_empty_certificate_projects_the_record_of_the_empty_certificate() {
    let certificate = ReadCertificate::new(Vec::new());
    assert_eq!(
        projected_record::<ReadCertificate>(b"[]"),
        Ok(encode_record(&certificate).unwrap())
    );
}

#[test]
fn an_out_of_order_certificate_is_refused_as_not_canonical() {
    let mut reversed = observations();
    reversed.sort_by(|left, right| right.cmp(left));
    let text = serde_json::to_string(&reversed).unwrap();
    let refusal = projected_record::<ReadCertificate>(text.as_bytes()).unwrap_err();
    assert!(
        refusal.contains("Order"),
        "a certificate out of canonical order is refused, got {refusal}"
    );
}

#[test]
fn a_duplicated_observation_is_refused_as_not_canonical() {
    let first = observation(ReadSelector::Policy, b"a");
    let text = serde_json::to_string(&vec![first.clone(), first]).unwrap();
    let refusal = projected_record::<ReadCertificate>(text.as_bytes()).unwrap_err();
    assert!(
        refusal.contains("Order"),
        "a duplicated observation is refused, got {refusal}"
    );
}

#[derive(Debug, PartialEq, Serialize, Deserialize, WireModel, WireSource)]
#[wire(view = ExaminedView)]
#[wire_source(error = ExaminedError, constructed, buffered_error = ExaminedBufferedError)]
struct Examined {
    reads: ReadCertificate,
}

#[test]
fn a_certificate_nested_in_a_constructed_declaration_projects_through_its_buffered_construction() {
    let value = Examined {
        reads: ReadCertificate::new(observations()),
    };
    let text = serde_json::to_string(&value).unwrap();
    assert_eq!(
        projected_record::<Examined>(text.as_bytes()),
        Ok(encode_record(&value).unwrap())
    );
}

#[test]
fn a_large_certificate_projects_without_retaining_its_observation_list() {
    let certificate = ReadCertificate::new(
        (0_u64..4096)
            .map(|index| observation(ReadSelector::Policy, &index.to_be_bytes()))
            .collect(),
    );
    let bytes = encode_record(&certificate).unwrap();
    drop(certificate);
    assert_large_certificate::<ReadCertificate>(&bytes);
    assert_large_certificate::<Buffered<ReadCertificate>>(&bytes);
    assert_large_certificate::<source_reference::Reference<ReadCertificate>>(&bytes);
}

#[test]
fn all_certificate_entrances_match_the_owned_record_and_identity_codecs() {
    let bytes = encode_record(&ReadCertificate::new(observations())).unwrap();
    let modes = [EmissionMode::Record, EmissionMode::Identity];
    source_parity::parity::<ReadCertificate>(&bytes, &modes);
    source_parity::parity_as::<Buffered<ReadCertificate>, ReadCertificate>(&bytes, &modes);
    source_parity::parity_as::<source_reference::Reference<ReadCertificate>, ReadCertificate>(
        &bytes, &modes,
    );
}

fn assert_large_certificate<T: SourceModel>(bytes: &[u8]) {
    let bounds = ResourceBounds::builder().pass_memory_bytes(16384).build();
    assert!(
        bytes.len() as u64 > bounds.limit(precision_resource_bounds::ResourceBound::PassMemory)
    );
    let memory = ScopedMemory::new(&bounds);
    let sibling = memory.reserve(32).unwrap();
    let measured = allocation_counter::measure(|| {
        let document = SourceDocument::parse(bytes, &memory).unwrap();
        for mode in [EmissionMode::Record, EmissionMode::Identity] {
            assert_eq!(
                document
                    .with_model::<T, Infallible>(&mut |value| {
                        let mut count = CountSink::default();
                        emit_scoped(value, mode, &mut count).unwrap();
                        assert_eq!(count.count(), bytes.len() as u64);
                        let mut compared = CompareSink::new(bytes);
                        emit_scoped(value, mode, &mut compared).unwrap();
                        compared.finish().unwrap();
                        Ok(ControlFlow::Continue(()))
                    })
                    .unwrap(),
                Projection::Completed
            );
        }
    });
    assert!(measured.bytes_max <= 4096 - 32, "{measured:?}");
    eprintln!(
        "read_certificate_source_bytes={} heap_peak_bytes={}",
        bytes.len(),
        measured.bytes_max
    );
    assert_eq!(memory.retained_bytes(), 32);
    drop(sibling);
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn complete_observation_validation_precedes_the_deferred_canonical_order() {
    let observation = observation(ReadSelector::Policy, b"same");
    let duplicate = serde_json::to_string(&observation).unwrap();
    let bytes = format!("[{duplicate},{duplicate}]");
    assert_certificate_refusal::<ReadCertificate>(bytes.as_bytes(), false);
    assert_certificate_refusal::<Buffered<ReadCertificate>>(bytes.as_bytes(), false);
    assert_certificate_refusal::<source_reference::Reference<ReadCertificate>>(
        bytes.as_bytes(),
        false,
    );
    let bytes =
        format!(r#"[{duplicate},{duplicate},{{"selector":{{"query":"policy"}},"witness":[]}}]"#);
    assert_certificate_refusal::<ReadCertificate>(bytes.as_bytes(), true);
    assert_certificate_refusal::<Buffered<ReadCertificate>>(bytes.as_bytes(), true);
    assert_certificate_refusal::<source_reference::Reference<ReadCertificate>>(
        bytes.as_bytes(),
        true,
    );
}

fn assert_certificate_refusal<T: SourceModel>(bytes: &[u8], invalid_final_witness: bool) {
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let sibling = memory.reserve(32).unwrap();
    let document = SourceDocument::parse(bytes, &memory).unwrap();
    let refusal = document
        .with_model::<T, Infallible>(&mut |_| panic!("invalid certificate reached its visitor"))
        .unwrap_err();
    let mut cause: &(dyn Error + 'static) = &refusal;
    let mut order = None;
    let mut identity = None;
    loop {
        if let Some(found) = cause.downcast_ref::<CanonicalSequenceError>() {
            order = Some(*found);
        }
        if let Some(found) = cause.downcast_ref::<InputIdentitySourceError>() {
            identity = Some(found);
        }
        let Some(source) = cause.source() else {
            break;
        };
        cause = source;
    }
    if invalid_final_witness {
        assert_eq!(order, None);
        assert!(
            matches!(
                identity,
                Some(InputIdentitySourceError::Shape(
                    SourceShapeError::Mismatch {
                        expected: SourceShape::Text,
                        found: SourceShape::Sequence,
                    }
                ))
            ),
            "{refusal:?}"
        );
    } else {
        assert_eq!(
            order,
            Some(CanonicalSequenceError::NotCanonical { position: 1 })
        );
        assert!(identity.is_none(), "{refusal:?}");
    }
    assert_eq!(memory.retained_bytes(), 32);
    drop(sibling);
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn each_certificate_entrance_preserves_stop_unwind_and_the_original_account() {
    let bytes = encode_record(&ReadCertificate::new(observations())).unwrap();
    assert_certificate_stop::<ReadCertificate>(&bytes);
    assert_certificate_stop::<Buffered<ReadCertificate>>(&bytes);
    assert_certificate_stop::<source_reference::Reference<ReadCertificate>>(&bytes);
}

fn assert_certificate_stop<T: SourceModel>(bytes: &[u8]) {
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
    let unwind = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _ = document.with_model::<T, Infallible>(&mut |_| panic!("certificate visitor unwind"));
    }));
    assert!(unwind.is_err());
    assert_eq!(memory.retained_bytes(), 32);
    drop(sibling);
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn canonical_observation_state_is_admitted_on_the_original_account_until_validation_finishes() {
    use precision_wire_model::{CanonicalSequence, ScratchGrant};
    let bytes = encode_record(&ReadCertificate::new(observations())).unwrap();
    let bounds = ResourceBounds::default();
    let admission = recording_admission::RecordingAdmission::new(&bounds);
    let memory = ScopedMemory::new(&admission);
    let sibling = memory.reserve(32).unwrap();
    let document = SourceDocument::parse(&bytes, &memory).unwrap();
    assert_eq!(
        document
            .with_model::<ReadCertificate, Infallible>(&mut |_| { Ok(ControlFlow::Continue(())) })
            .unwrap(),
        Projection::Completed
    );
    let state = std::mem::size_of::<CanonicalSequence<ReadObservation>>()
        + std::mem::size_of::<ScratchGrant<'_>>();
    assert!(
        admission.reserved(state as u64),
        "canonical state and its authority require {state} bytes"
    );
    assert!(admission.peak() >= state as u64 + 32);
    assert!(admission.reserved_over(state as u64, 32));
    assert_eq!(memory.retained_bytes(), 32);
    drop(sibling);
    assert_eq!(memory.retained_bytes(), 0);
}
