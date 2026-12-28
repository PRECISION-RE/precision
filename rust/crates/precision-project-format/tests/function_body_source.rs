//! Streamed function bodies: the canonical record projects the owned body's record; each rule refuses its cause.

#![cfg(test)]
#![forbid(unsafe_code)]

use std::convert::Infallible;
use std::error::Error;
use std::ops::ControlFlow;

use precision_binary_model::{StageAddress, StageRange, VirtualAddress};
use precision_claims::{FunctionBody, FunctionBodyError};
use precision_project_format::{
    ByteSink, CountSink, EmissionMode, ModelSourceError, SourceDocument, emit_scoped, encode_record,
};
use precision_resource_bounds::ResourceBounds;
use precision_resource_bounds::ScopedMemory;
use precision_wire_model::{CanonicalSequenceError, Projection, SourceConstruction, SourceModel};
use precision_wire_model_derive::{WireModel, WireSource};
use serde::{Deserialize, Serialize};

#[path = "support/pass_memory.rs"]
mod pass_memory;

/// A body held by a non-constructed declaration: an unbounded list is streamed, not constructed.
#[derive(Debug, PartialEq, Serialize, Deserialize, WireModel, WireSource)]
#[wire(view = BodiedView)]
#[wire_source(error = BodiedError, buffered_error = BodiedBufferedError)]
struct Bodied {
    body: FunctionBody,
}

/// Projects the source of `text` as `Declared` and returns its canonical record emission.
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

fn range(start: u64, length: u64) -> StageRange {
    StageRange::new(
        StageAddress::RuntimeImage(VirtualAddress::new(start)),
        length,
    )
    .unwrap()
}

#[path = "support/owned_capacity.rs"]
mod owned_capacity;

#[test]
fn the_constructed_body_keeps_its_admitted_tail_without_normalizing_it_again() {
    for count in [2, 6] {
        let ranges = (0..count).map(|i| range(0x1000 + i * 0x40, 16)).collect();
        let body = FunctionBody::new(ranges).unwrap();
        let text = serde_json::to_string(&body).unwrap();
        let request = (
            if count == 2 { 4 } else { 8 },
            size_of::<StageRange>() as u64,
        );
        owned_capacity::check_owned_capacity::<FunctionBody>(&text, request);
        owned_capacity::check_owned_capacity::<precision_wire_model::Buffered<FunctionBody>>(
            &text, request,
        );
    }
}

#[test]
fn a_canonical_body_projects_the_record_of_the_owned_body() {
    let value = Bodied {
        body: FunctionBody::new(vec![range(0x1000, 16), range(0x1040, 8)]).unwrap(),
    };
    let text = serde_json::to_string(&value).unwrap();
    assert_eq!(
        projected_record::<Bodied>(text.as_bytes()),
        Ok(encode_record(&value).unwrap())
    );
}

#[test]
fn each_body_rule_is_refused_by_its_cause() {
    let range_text =
        |start: u64, length: u64| serde_json::to_string(&range(start, length)).unwrap();
    let body = |ranges: &str| format!(r#"{{"body":{{"ranges":[{ranges}]}}}}"#);
    let refusals = [
        (body(""), "Empty"),
        (body(&range_text(0x1000, 0)), "EmptyRange"),
        (
            body(&format!(
                "{},{}",
                range_text(0x1000, 8),
                serde_json::to_string(
                    &StageRange::new(
                        StageAddress::FileImage(precision_binary_model::FileOffset::new(0)),
                        8
                    )
                    .unwrap()
                )
                .unwrap()
            )),
            "MixedStages",
        ),
        (
            body(&format!(
                "{},{}",
                range_text(0x1040, 8),
                range_text(0x1000, 16)
            )),
            "NotCanonical",
        ),
        (
            body(&format!(
                "{},{}",
                range_text(0x1000, 16),
                range_text(0x1010, 8)
            )),
            "NotCanonical",
        ),
    ];
    for (text, cause) in refusals {
        let refusal = projected_record::<Bodied>(text.as_bytes()).unwrap_err();
        assert!(
            refusal.contains(cause),
            "{cause} is refused, got {refusal} for {text}"
        );
    }
}

/// Projects the body record in `bytes` once and counts its emission, when the ceiling admits both.
fn counts_body(bytes: &[u8], memory: &ScopedMemory<'_, ResourceBounds>) -> bool {
    let Ok(document) = SourceDocument::parse(bytes, memory) else {
        return false;
    };
    let mut counted = None;
    let mut calls = 0;
    let outcome = document.with_model::<FunctionBody, Infallible>(&mut |value| {
        calls += 1;
        assert_eq!(calls, 1, "the consumer is called once");
        let mut output = CountSink::default();
        // A ceiling too low for the emission stops it, which leaves the record uncounted.
        if emit_scoped(value, EmissionMode::Record, &mut output).is_ok() {
            counted = Some(output.count());
        }
        Ok(ControlFlow::Continue(()))
    });
    matches!(outcome, Ok(Projection::Completed)) && counted == Some(bytes.len() as u64)
}

#[test]
fn a_large_canonical_body_projects_without_retaining_its_ranges() {
    let record = |ranges: u64| {
        let body =
            FunctionBody::new((0..ranges).map(|index| range(index * 4, 1)).collect()).unwrap();
        encode_record(&body).unwrap()
    };
    // The ceiling is what two ranges need: a projection that retained its ranges would need more for more of them.
    let short = record(2);
    let ceiling = pass_memory::least_pass_memory(|bounds| {
        let memory = ScopedMemory::new(bounds);
        memory
            .reserve(32)
            .is_ok_and(|_sibling| counts_body(&short, &memory))
    });
    let bytes = record(4096);
    let bounds = ResourceBounds::builder().pass_memory_bytes(ceiling).build();
    assert!(bytes.len() as u64 > ceiling);
    let memory = ScopedMemory::new(&bounds);
    let sibling = memory.reserve(32).unwrap();
    let mut projected = false;
    let allocations = allocation_counter::measure(|| {
        projected = counts_body(&bytes, &memory);
    });
    assert!(projected, "4096 ranges project under the ceiling of two");
    assert!(allocations.bytes_max <= ceiling - 32, "{allocations:?}");
    eprintln!(
        "body_source_bytes={} heap_peak_bytes={}",
        bytes.len(),
        allocations.bytes_max
    );
    assert_eq!(memory.retained_bytes(), 32);
    drop(sibling);
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn complete_range_validation_precedes_the_first_canonical_failure() {
    type BodySourceError = <FunctionBody as SourceModel>::Error;

    let high = serde_json::to_string(&range(64, 1)).unwrap();
    let low = serde_json::to_string(&range(16, 1)).unwrap();
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let sibling = memory.reserve(32).unwrap();
    let bytes = format!(r#"{{"ranges":[{high},{low}]}}"#);
    let document = SourceDocument::parse(bytes.as_bytes(), &memory).unwrap();
    assert!(matches!(
        document.with_model::<FunctionBody, Infallible>(&mut |_| {
            panic!("noncanonical ranges reached the visitor")
        }),
        Err(ModelSourceError::Domain {
            source: BodySourceError::NotCanonical(CanonicalSequenceError::NotCanonical {
                position: 1
            })
        })
    ));
    let empty = range(128, 0);
    let other = StageRange::new(
        StageAddress::FileImage(precision_binary_model::FileOffset::new(128)),
        1,
    )
    .unwrap();
    for (last, expected) in [
        (
            empty,
            FunctionBodyError::EmptyRange {
                start: empty.start(),
            },
        ),
        (
            other,
            FunctionBodyError::MixedStages {
                expected: precision_binary_model::ImageStage::RuntimeImage,
                actual: precision_binary_model::ImageStage::FileImage,
            },
        ),
    ] {
        let last = serde_json::to_string(&last).unwrap();
        let bytes = format!(r#"{{"ranges":[{high},{low},{last}]}}"#);
        let document = SourceDocument::parse(bytes.as_bytes(), &memory).unwrap();
        let refusal = document
            .with_model::<FunctionBody, Infallible>(&mut |_| {
                panic!("invalid final range reached the visitor")
            })
            .unwrap_err();
        let mut cause: &dyn Error = &refusal;
        loop {
            if let Some(actual) = cause.downcast_ref::<FunctionBodyError>() {
                assert_eq!(*actual, expected);
                break;
            }
            cause = cause.source().expect("the original body cause survives");
        }
        assert_eq!(memory.retained_bytes(), 32);
    }
    drop(sibling);
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn explicit_owned_construction_and_borrowed_stop_preserve_the_body() {
    let body = FunctionBody::new(vec![range(16, 1), range(64, 2)]).unwrap();
    let bytes = encode_record(&body).unwrap();
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let sibling = memory.reserve(32).unwrap();
    let document = SourceDocument::parse(&bytes, &memory).unwrap();
    let mut calls = 0;
    let outcome = document.with_model::<FunctionBody, Infallible>(&mut |_| {
        calls += 1;
        Ok(ControlFlow::Break(()))
    });
    assert_eq!(outcome.unwrap(), Projection::Stopped);
    assert_eq!(calls, 1);
    let mut constructed = None;
    assert_eq!(
        document
            .project(&mut |context, node| {
                let ControlFlow::Continue(body) = FunctionBody::construct_direct(
                    &precision_wire_model::ModelOperation::raw(context),
                    node,
                )
                .unwrap() else {
                    return ControlFlow::Break(());
                };
                constructed = Some(body);
                ControlFlow::Continue(())
            })
            .unwrap(),
        Projection::Completed
    );
    assert_eq!(constructed.unwrap(), body);
    assert_eq!(memory.retained_bytes(), 32);
    drop(sibling);
    assert_eq!(memory.retained_bytes(), 0);
}
