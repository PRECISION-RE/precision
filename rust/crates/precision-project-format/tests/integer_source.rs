//! Production integer source validation and immutable emission parity.

#![cfg(test)]
#![forbid(unsafe_code)]

use std::convert::Infallible;
use std::num::IntErrorKind;
use std::ops::ControlFlow;

use precision_project_format::{
    ByteSink, CompareSink, CountSink, EmissionMode, EmissionSink, HashSink, ModelSourceError,
    SourceDocument, SourceError, emit_scoped, encode_identity, encode_record,
};
use precision_resource_bounds::ScopedMemory;
use precision_resource_bounds::{ResourceBound, ResourceBoundError, ResourceBounds};
use precision_types::{IntegerSourceError, IntegerValue, IntegerValueParseError};
use precision_wire_model::{
    Buffered, BufferedModelError, CollectionSourceError, Projection, ScalarSourceError,
    SourceModel, SourceShape, SourceShapeError,
};

#[path = "support/owned_capacity.rs"]
mod owned_capacity;
#[path = "support/recording_admission.rs"]
mod recording_admission;
#[path = "support/source_reference.rs"]
mod source_reference;

#[test]
fn real_integer_source_preserves_record_identity_count_hash_and_emission() {
    assert_integer_source_parity::<IntegerValue>();
}

fn assert_integer_source_parity<T: SourceModel>() {
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    for bytes in [
        vec![0],
        vec![0, 128],
        vec![128],
        vec![255, 127],
        vec![127; 8193],
    ] {
        let owned = IntegerValue::from_canonical_bytes_be(&bytes).unwrap();
        let source = encode_record(&owned).unwrap();
        let document = SourceDocument::parse(&source, &memory).unwrap();
        for (mode, expected) in [
            (EmissionMode::Record, source.clone()),
            (EmissionMode::Identity, encode_identity(&owned).unwrap()),
        ] {
            let mut owned_hash = HashSink::new();
            emit_scoped(&owned, mode, &mut owned_hash).unwrap();
            let expected_hash = owned_hash.finish();
            assert_eq!(
                document
                    .with_model::<T, Infallible>(&mut |value| {
                        let mut count = CountSink::default();
                        emit_scoped(value, mode, &mut count).unwrap();
                        assert_eq!(count.count(), expected.len() as u64);
                        let mut hash = HashSink::new();
                        emit_scoped(value, mode, &mut hash).unwrap();
                        assert_eq!(hash.finish(), expected_hash);
                        let mut compare = CompareSink::new(&expected);
                        emit_scoped(value, mode, &mut compare).unwrap();
                        compare.finish().unwrap();
                        let mut output = ByteSink::default();
                        emit_scoped(value, mode, &mut output).unwrap();
                        assert_eq!(output.into_bytes(), expected);
                        Ok(ControlFlow::Continue(()))
                    })
                    .unwrap(),
                Projection::Completed
            );
        }
    }
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn owned_integer_backing_is_admitted_once_and_held_until_delivery() {
    use owned_capacity::check_owned_capacity;

    // Nine inline bytes cover one native magnitude with its sign byte.
    for (length, capacity) in [(10, 10), (11, 20), (21, 40), (41, 80)] {
        let bytes = vec![127_u8; length];
        let text = serde_json::to_string(&bytes).unwrap();
        let request = (capacity, size_of::<u8>() as u64);
        check_owned_capacity::<IntegerValue>(&text, request);
        check_owned_capacity::<Buffered<IntegerValue>>(&text, request);
        check_owned_capacity::<Vec<IntegerValue>>(&format!("[[0],{text}]"), request);
    }
}

#[test]
fn invalid_late_bytes_precede_redundant_sign_validation() {
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    for source in [b"[0,0,256]".as_slice(), b"[0,0,\"x\"]"] {
        assert!(serde_json::from_slice::<IntegerValue>(source).is_err());
        let document = SourceDocument::parse(source, &memory).unwrap();
        let mut effects = 0;
        let error = document
            .with_model::<IntegerValue, Infallible>(&mut |_| {
                effects += 1;
                Ok(ControlFlow::Continue(()))
            })
            .unwrap_err();
        let ModelSourceError::Domain {
            source:
                IntegerSourceError::Sequence(CollectionSourceError::Element { index: 2, source }),
        } = error
        else {
            panic!("late byte must precede canonical prefix: {error:?}")
        };
        match source {
            ScalarSourceError::Integer { source, .. } => {
                assert_eq!(source.kind(), &IntErrorKind::PosOverflow);
            }
            ScalarSourceError::Shape(_) => {}
            ScalarSourceError::NegativeZero { target } => {
                panic!("positive overflow or text cannot be negative zero: {target}")
            }
            other => panic!("unexpected late byte cause: {other:?}"),
        }
        assert_eq!(effects, 0);
    }
    for source in [b"[]".as_slice(), b"[0,0]"] {
        let document = SourceDocument::parse(source, &memory).unwrap();
        let error = document
            .with_model::<IntegerValue, Infallible>(&mut |_| {
                panic!("invalid model cannot reach a sink")
            })
            .unwrap_err();
        assert!(matches!(
            error,
            ModelSourceError::Domain {
                source: IntegerSourceError::Canonical(
                    IntegerValueParseError::Empty | IntegerValueParseError::RedundantSignExtension
                )
            }
        ));
    }
}

#[test]
fn source_resource_and_original_caller_causes_remain_distinct() {
    let mut bounds = ResourceBounds::default();
    bounds.set_limit(ResourceBound::PassMemory, 1);
    let memory = ScopedMemory::new(&bounds);
    let document = SourceDocument::parse(b"[0]", &memory).unwrap();
    let error = document
        .with_model::<IntegerValue, Infallible>(&mut |_| panic!("no model admitted"))
        .unwrap_err();
    assert!(matches!(
        error,
        ModelSourceError::Source {
            source: SourceError::Admission {
                source: ResourceBoundError::LimitReached {
                    bound: ResourceBound::PassMemory,
                    limit: 1,
                    attempted,
                },
                ..
            }
        } if attempted > 1
    ));
    assert_eq!(memory.retained_bytes(), 0);
    let bounds = ResourceBounds::default();
    let limit = bounds.limit(ResourceBound::PassMemory);
    let admission = recording_admission::RecordingAdmission::new(&bounds);
    let memory = ScopedMemory::new(&admission);
    let document = SourceDocument::parse(b"[0]", &memory).unwrap();
    let mut model_calls = 0;
    let model_error = document
        .project(&mut |context, source| {
            model_calls += 1;
            let held = memory.reserve(limit - memory.retained_bytes()).unwrap();
            let model = <IntegerValue as precision_wire_model::SourceModel>::with_source(
                &precision_wire_model::ModelOperation::raw(context),
                source,
                &mut |_| panic!("unadmitted integer cannot reach a consumer"),
            );
            assert!(model.is_err());
            drop(held);
            ControlFlow::Continue(())
        })
        .unwrap_err();
    let (retained, requested) = admission
        .refused_reservation()
        .expect("original integer admission was refused");
    assert_eq!(retained, limit);
    assert!(requested > 0);
    assert!(matches!(
        model_error,
        SourceError::Admission {
            source: ResourceBoundError::LimitReached {
                bound: ResourceBound::PassMemory,
                    limit: actual,
                    attempted,
            },
            ..
        } if actual == limit && attempted == retained + requested
    ));
    assert_eq!(model_calls, 1);
    assert_eq!(memory.retained_bytes(), 0);
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let document = SourceDocument::parse(b"[0]", &memory).unwrap();
    let error = document
        .with_model::<IntegerValue, std::io::Error>(&mut |_| {
            Err(std::io::Error::new(
                std::io::ErrorKind::UnexpectedEof,
                String::from_utf8(vec![0xff]).unwrap_err(),
            ))
        })
        .unwrap_err();
    let ModelSourceError::Visitor { source } = error else {
        panic!("original caller cause")
    };
    assert_eq!(source.kind(), std::io::ErrorKind::UnexpectedEof);
    assert_eq!(
        source
            .get_ref()
            .unwrap()
            .downcast_ref::<std::string::FromUtf8Error>()
            .unwrap()
            .as_bytes(),
        &[0xff]
    );
}

#[test]
fn huge_integer_source_has_bounded_requested_allocator_peak_without_bigint_or_full_array_copy() {
    assert_huge_integer_source::<IntegerValue>();
}

#[test]
fn buffered_and_referenced_integer_sources_do_not_construct_bigint_or_copy_the_array() {
    assert_huge_integer_source::<Buffered<IntegerValue>>();
    assert_huge_integer_source::<source_reference::Reference<IntegerValue>>();
}

#[test]
fn buffered_integer_entrances_preserve_complete_typed_validation_and_emission() {
    assert_integer_source_parity::<Buffered<IntegerValue>>();
    assert_integer_source_parity::<source_reference::Reference<IntegerValue>>();
    assert_buffered_integer_failures::<Buffered<IntegerValue>>();
    assert_buffered_integer_failures::<source_reference::Reference<IntegerValue>>();
}

fn assert_buffered_integer_failures<
    T: SourceModel<Error = BufferedModelError<IntegerSourceError>>,
>() {
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let sibling = memory.reserve(32).unwrap();
    for (bytes, canonical) in [
        (b"[]".as_slice(), IntegerValueParseError::Empty),
        (
            b"[0,0]".as_slice(),
            IntegerValueParseError::RedundantSignExtension,
        ),
    ] {
        let document = SourceDocument::parse(bytes, &memory).unwrap();
        let failure = document
            .with_model::<T, Infallible>(&mut |_| {
                panic!("a noncanonical integer reached the visitor")
            })
            .unwrap_err();
        let ModelSourceError::Domain {
            source:
                BufferedModelError::Domain {
                    source: IntegerSourceError::Canonical(actual),
                },
        } = failure
        else {
            panic!("original canonical cause: {failure:?}")
        };
        assert_eq!(actual, canonical);
    }
    for bytes in [b"[0,0,256]".as_slice(), b"[0,0,\"x\"]"] {
        let document = SourceDocument::parse(bytes, &memory).unwrap();
        let failure = document
            .with_model::<T, Infallible>(&mut |_| {
                panic!("an invalid final byte reached the visitor")
            })
            .unwrap_err();
        let ModelSourceError::Domain {
            source:
                BufferedModelError::Domain {
                    source:
                        IntegerSourceError::Sequence(CollectionSourceError::Element {
                            index: 2,
                            source,
                        }),
                },
        } = failure
        else {
            panic!("final byte precedes canonical prefix: {failure:?}")
        };
        if bytes == b"[0,0,256]" {
            let ScalarSourceError::Integer {
                target: "u8",
                source,
            } = source
            else {
                panic!("exact u8 conversion cause: {source:?}")
            };
            assert_eq!(source.kind(), &IntErrorKind::PosOverflow);
        } else {
            assert!(matches!(
                source,
                ScalarSourceError::Shape(SourceShapeError::Mismatch {
                    expected: SourceShape::Number,
                    found: SourceShape::Text
                })
            ));
        }
    }
    let document = SourceDocument::parse(b"[0,128]", &memory).unwrap();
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
    let panic = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _ = document
            .with_model::<T, Infallible>(&mut |_| panic!("buffered integer visitor unwind"));
    }));
    assert!(panic.is_err());
    assert_eq!(memory.retained_bytes(), 32);
    drop(sibling);
    assert_eq!(memory.retained_bytes(), 0);
}

fn assert_huge_integer_source<T: SourceModel>() {
    let bytes = serde_json::to_vec(&vec![127_u8; 100_000]).unwrap();
    let mut expected_hash = HashSink::new();
    expected_hash.accept(&bytes).unwrap();
    let expected_hash = expected_hash.finish();
    let mut bounds = ResourceBounds::default();
    bounds.set_limit(ResourceBound::PassMemory, 4096);
    let memory = ScopedMemory::new(&bounds);
    let sibling = memory.reserve(32).unwrap();
    let measured = allocation_counter::measure(|| {
        let document = SourceDocument::parse(&bytes, &memory).unwrap();
        for mode in [EmissionMode::Record, EmissionMode::Identity] {
            assert_eq!(
                document
                    .with_model::<T, Infallible>(&mut |value| {
                        let mut count = CountSink::default();
                        emit_scoped(value, mode, &mut count).unwrap();
                        assert_eq!(count.count(), bytes.len() as u64);
                        let mut hash = HashSink::new();
                        emit_scoped(value, mode, &mut hash).unwrap();
                        assert_eq!(hash.finish(), expected_hash);
                        let mut compare = CompareSink::new(&bytes);
                        emit_scoped(value, mode, &mut compare).unwrap();
                        compare.finish().unwrap();
                        Ok(ControlFlow::Continue(()))
                    })
                    .unwrap(),
                Projection::Completed
            );
        }
    });
    assert!(bytes.len() > usize::try_from(bounds.limit(ResourceBound::PassMemory)).unwrap());
    assert!(
        measured.bytes_max <= bounds.limit(ResourceBound::PassMemory) - 32,
        "{measured:?}"
    );
    assert_eq!(measured.bytes_current, 0);
    assert_eq!(memory.retained_bytes(), 32);
    drop(sibling);
    assert_eq!(memory.retained_bytes(), 0);
    println!(
        "source_bytes={} requested_layout_peak={} allocations={}",
        bytes.len(),
        measured.bytes_max,
        measured.count_total
    );
}

#[test]
fn primitive_integer_emission_uses_the_existing_fixed_decimal_buffer() {
    let safe = u64::try_from(precision_decimal_integer::MAX_SAFE_JSON_INTEGER).unwrap();
    let sources: [&dyn precision_wire_model::WireValue; 5] =
        [&0_u8, &safe, &-1_i64, &i128::MIN, &u128::MAX];
    let measured = allocation_counter::measure(|| {
        for source in sources {
            for mode in [EmissionMode::Record, EmissionMode::Identity] {
                let mut sink = CountSink::default();
                emit_scoped(source, mode, &mut sink).unwrap();
                assert!(sink.count() > 0);
            }
        }
    });
    assert_eq!(measured.bytes_total, 0);
    assert_eq!(measured.count_total, 0);
}
