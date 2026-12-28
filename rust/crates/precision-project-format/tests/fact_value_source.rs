//! Fact values project their validated payload sources.
#![cfg(test)]
#![forbid(unsafe_code)]

use std::collections::BTreeSet;
use std::convert::Infallible;
use std::error::Error;
use std::ops::ControlFlow;

use precision_abi::{
    CallingConventionName, ParameterIndex, ReturnIndex, StackLocation, StorageLocation,
    StoragePiece, ValueStorage,
};
use precision_binary_model::{
    BitCount, ByteCount, ByteDisplacement, StageAddress, StageRange, VirtualAddress,
};
use precision_bounded_text::TextKind;
use precision_claims::{
    CommentKind, CommentText, ConventionAssertion, DataTypeAssertion, FactKind, FactValue,
    FunctionBody, SetAssertion, SetExtent,
};
use precision_project_format::{
    ByteSink, CountSink, EmissionError, EmissionMode, SourceDocument, emit_scoped, encode_record,
};
use precision_resource_bounds::ResourceBounds;
use precision_resource_bounds::ScopedMemory;
use precision_types::IntegerValue;
use precision_wire_model::{Buffered, Projection, SourceModel};

#[path = "../../precision-claims/tests/fact_fixtures/data_type_assertions.rs"]
mod data_type_assertions;
#[path = "../../precision-claims/tests/fact_fixtures/mod.rs"]
mod fact_fixtures;
#[path = "support/source_parity.rs"]
mod source_parity;
#[path = "support/source_reference.rs"]
mod source_reference;

/// Projects the validated value of `text` as `Declared` and returns its canonical record emission.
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

const CALLING_CONVENTION: &str =
    r#"{"kind":"calling_convention","assertion":{"component":"stack_cleanup","bytes":"8"}}"#;

const SWITCH_TARGETS: &str = r#"{"kind":"switch_targets","targets":{"members":[{"stage":"file_image","address":"8"},{"stage":"file_image","address":"16"}],"extent":"open"}}"#;

const UNSORTED_TARGETS: &str = r#"{"kind":"switch_targets","targets":{"members":[{"stage":"file_image","address":"16"},{"stage":"file_image","address":"8"}],"extent":"open"}}"#;

#[test]
fn a_calling_convention_fact_streams_to_the_record_of_its_owned_value() {
    let owned: FactValue = serde_json::from_str(CALLING_CONVENTION).unwrap();
    assert_eq!(
        projected_record::<FactValue>(CALLING_CONVENTION.as_bytes()),
        Ok(encode_record(&owned).unwrap())
    );
}

#[test]
fn a_switch_targets_fact_streams_to_the_record_of_its_owned_set() {
    let owned: FactValue = serde_json::from_str(SWITCH_TARGETS).unwrap();
    assert_eq!(
        projected_record::<FactValue>(SWITCH_TARGETS.as_bytes()),
        Ok(encode_record(&owned).unwrap())
    );
}

#[test]
fn switch_targets_out_of_canonical_order_are_refused() {
    let error = projected_record::<FactValue>(UNSORTED_TARGETS.as_bytes()).unwrap_err();
    assert!(
        error.contains("NotCanonical") || error.contains("canonical"),
        "{error}"
    );
}

const FUNCTION_BOUNDARIES: &str = r#"{"kind":"function_boundaries","body":{"ranges":[{"stage":"file_image","range":{"start":"8","length":"4"}}]}}"#;

#[test]
fn a_function_boundaries_fact_streams_to_the_record_of_its_owned_body() {
    let owned: FactValue = serde_json::from_str(FUNCTION_BOUNDARIES).unwrap();
    assert_eq!(
        projected_record::<FactValue>(FUNCTION_BOUNDARIES.as_bytes()),
        Ok(encode_record(&owned).unwrap())
    );
}

#[test]
fn a_large_integer_fact_streams_without_constructing_the_owned_payload() {
    let value = FactValue::DataType {
        assertion: DataTypeAssertion::ObservedInteger {
            value: IntegerValue::from_canonical_bytes_be(&vec![127; 100_000]).unwrap(),
        },
    };
    let bytes = encode_record(&value).unwrap();
    drop(value);
    assert_large_fact_value_source::<FactValue>(&bytes);
    assert_large_fact_value_source::<Buffered<FactValue>>(&bytes);
    assert_large_fact_value_source::<source_reference::Reference<FactValue>>(&bytes);
}

fn assert_large_fact_value_source<T: SourceModel>(bytes: &[u8]) {
    let bounds = ResourceBounds::builder().pass_memory_bytes(16384).build();
    let memory = ScopedMemory::new(&bounds);
    let sibling = memory.reserve(32).unwrap();
    let measured = allocation_counter::measure(|| {
        let document = SourceDocument::parse(bytes, &memory).unwrap();
        for mode in [EmissionMode::Record, EmissionMode::Identity] {
            assert_eq!(
                document
                    .with_model::<T, Infallible>(&mut |value| {
                        let mut output = CountSink::default();
                        let emitted = emit_scoped(value, mode, &mut output);
                        if matches!(emitted, Err(EmissionError::Stopped)) {
                            // The document owns any original source refusal.
                            return Ok(ControlFlow::Break(()));
                        }
                        emitted.unwrap();
                        assert_eq!(output.count(), bytes.len() as u64);
                        let mut compared = precision_project_format::CompareSink::new(bytes);
                        let emitted = emit_scoped(value, mode, &mut compared);
                        if matches!(emitted, Err(EmissionError::Stopped)) {
                            return Ok(ControlFlow::Break(()));
                        }
                        emitted.unwrap();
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
        "fact_value_source_bytes={} heap_peak_bytes={}",
        bytes.len(),
        measured.bytes_max
    );
    assert_eq!(memory.retained_bytes(), 32);
    drop(sibling);
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn every_fact_value_kind_matches_both_owned_codecs_through_each_entrance() {
    let values = fact_fixtures::values().unwrap();
    assert_eq!(
        values.iter().map(FactValue::kind).collect::<BTreeSet<_>>(),
        BTreeSet::from(FactKind::ALL)
    );
    for value in values {
        assert_fact_value_parity(&value);
    }
}

fn assert_fact_value_parity(value: &FactValue) {
    let bytes = serde_json::to_vec(value).unwrap();
    let modes = [EmissionMode::Record, EmissionMode::Identity];
    source_parity::parity::<FactValue>(&bytes, &modes);
    source_parity::parity_as::<Buffered<FactValue>, FactValue>(&bytes, &modes);
    source_parity::parity_as::<source_reference::Reference<FactValue>, FactValue>(&bytes, &modes);
}

#[test]
fn every_data_type_assertion_preserves_its_owned_value_without_claim_normalization() {
    for assertion in data_type_assertions::assertions().unwrap() {
        assert_fact_value_parity(&FactValue::DataType { assertion });
    }
}

#[test]
fn convention_labels_and_storage_components_preserve_the_owned_payload() {
    let storage = ValueStorage::builder()
        .size(BitCount::new(32))
        .pieces(vec![
            StoragePiece::builder()
                .value_offset(BitCount::new(0))
                .location(StorageLocation::Stack {
                    location: StackLocation::builder()
                        .offset(ByteDisplacement::new(-4))
                        .size(BitCount::new(32))
                        .build()
                        .unwrap(),
                })
                .build(),
        ])
        .build()
        .unwrap();
    for assertion in [
        ConventionAssertion::Label {
            name: CallingConventionName::new("convention-é-𐐀").unwrap(),
        },
        ConventionAssertion::ParameterLocation {
            index: ParameterIndex::new(2),
            storage: storage.clone(),
        },
        ConventionAssertion::ReturnLocation {
            index: ReturnIndex::new(1),
            storage,
        },
        ConventionAssertion::StackCleanup {
            bytes: ByteCount::new(8),
        },
    ] {
        assert_fact_value_parity(&FactValue::CallingConvention { assertion });
    }
}

#[test]
fn large_text_targets_and_function_ranges_keep_bounded_borrowed_payloads() {
    let address = |offset| StageAddress::RuntimeImage(VirtualAddress::new(offset));
    let targets = SetAssertion::builder()
        .members((0..4096).map(|index| address(index * 4)).collect())
        .extent(SetExtent::Closed)
        .build();
    let values = [
        FactValue::Comment {
            text: CommentText::new("c".repeat(CommentKind::MAX_BYTES)).unwrap(),
        },
        FactValue::CallTargets {
            targets: targets.clone(),
        },
        FactValue::SwitchTargets { targets },
        FactValue::FunctionBoundaries {
            body: FunctionBody::new(
                (0..4096)
                    .map(|index| StageRange::new(address(index * 4), 1).unwrap())
                    .collect(),
            )
            .unwrap(),
        },
    ];
    let encoded: Vec<_> = values
        .iter()
        .map(|value| encode_record(value).unwrap())
        .collect();
    drop(values);
    for bytes in encoded {
        assert_large_fact_value_source::<FactValue>(&bytes);
        assert_large_fact_value_source::<Buffered<FactValue>>(&bytes);
        assert_large_fact_value_source::<source_reference::Reference<FactValue>>(&bytes);
    }
}

#[test]
fn each_value_source_entrance_validates_the_final_integer_byte_before_its_sign_prefix() {
    assert_invalid_integer_fact::<FactValue>();
    assert_invalid_integer_fact::<Buffered<FactValue>>();
    assert_invalid_integer_fact::<source_reference::Reference<FactValue>>();
}

fn assert_invalid_integer_fact<T: SourceModel>() {
    let bytes =
        br#"{"kind":"data_type","assertion":{"component":"observed_integer","value":[0,0,256]}}"#;
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let sibling = memory.reserve(32).unwrap();
    let document = SourceDocument::parse(bytes, &memory).unwrap();
    let failure = document
        .with_model::<T, Infallible>(&mut |_| {
            panic!("an invalid final integer byte reached the fact visitor")
        })
        .unwrap_err();
    assert!(matches!(
        &failure,
        precision_project_format::ModelSourceError::Domain { .. }
    ));
    let mut cause: &(dyn Error + 'static) = &failure;
    loop {
        if let Some(integer) = cause.downcast_ref::<precision_types::IntegerSourceError>() {
            let precision_types::IntegerSourceError::Sequence(
                precision_wire_model::CollectionSourceError::Element {
                    index: 2,
                    source:
                        precision_wire_model::ScalarSourceError::Integer {
                            target: "u8",
                            source,
                        },
                },
            ) = integer
            else {
                panic!("the final byte must precede redundant-sign validation: {integer:?}")
            };
            assert_eq!(source.kind(), &std::num::IntErrorKind::PosOverflow);
            break;
        }
        cause = cause
            .source()
            .expect("walkable original integer source cause");
    }
    assert_eq!(memory.retained_bytes(), 32);
    drop(sibling);
    assert_eq!(memory.retained_bytes(), 0);
}
