mod mapping_failures;

use super::NativeQualificationMapping;
use precision_binary_model::ByteCount;
use precision_binary_model::{FileOffset, StageMappingError, VirtualAddress};
use precision_decoder::{DecodeError, InstructionEncodingError};
use precision_fixtures::survives;
use precision_static_analysis::NativeQualificationRefusal as Refusal;
use protovalidate_buffa::Validate;
use serde_json::{Value, json};

fn check(original: &Refusal, expected: &Value) {
    let projected = NativeQualificationMapping::refusal(original);
    projected.validate().unwrap();
    survives(&projected);
    assert_eq!(&serde_json::to_value(projected).unwrap(), expected);
}

#[test]
fn scalar_refusals_keep_zero_oneof_presence_and_full_width_addresses() {
    for address in [0, u64::MAX] {
        let held = VirtualAddress::new(address);
        let text = address.to_string();
        check(
            &Refusal::UnprovenRoot { address: held },
            &json!({"unprovenRoot":text}),
        );
        check(
            &Refusal::PresentationOnly { address: held },
            &json!({"presentationOnly":text}),
        );
        check(
            &Refusal::NotExecutable { address: held },
            &json!({"notExecutable":text}),
        );
    }
}

#[test]
fn nested_refusals_keep_each_original_numeric_field_and_distinct_cause() {
    let address = VirtualAddress::new(u64::MAX);
    let file = FileOffset::new(u64::MAX);
    let text = u64::MAX.to_string();
    check(
        &Refusal::Mapping {
            address,
            source: StageMappingError::EmptySegment,
        },
        &json!({"mapping":{"address":text,"source":{"emptySegment":true}}}),
    );
    check(
        &Refusal::InvalidLength {
            address,
            length: u8::MAX,
            available: usize::MAX,
        },
        &json!({"invalidLength":{"address":text,"length":u8::MAX,"available":usize::MAX.to_string()}}),
    );
    check(
        &Refusal::AddressOverflow {
            address,
            length: u8::MAX,
        },
        &json!({"addressOverflow":{"address":text,"length":u8::MAX}}),
    );
    check(
        &Refusal::Immediate {
            address,
            target: VirtualAddress::new(u64::MAX - 1),
        },
        &json!({"immediate":{"address":text,"target":(u64::MAX-1).to_string()}}),
    );
    check(
        &Refusal::Noncontiguous {
            address,
            first: FileOffset::new(u64::MAX - 1),
            last: file,
            length: u8::MAX,
        },
        &json!({"noncontiguous":{"address":text,"first":(u64::MAX-1).to_string(),"last":text,"length":u8::MAX}}),
    );
    check(
        &Refusal::BackingUnavailable {
            address,
            file_offset: file,
            length: u8::MAX,
        },
        &json!({"backingUnavailable":{"address":text,"fileOffset":text,"length":u8::MAX}}),
    );
    check(
        &Refusal::BackingMismatch {
            address,
            file_offset: file,
            length: u8::MAX,
        },
        &json!({"backingMismatch":{"address":text,"fileOffset":text,"length":u8::MAX}}),
    );
}

#[test]
fn every_decoder_cause_remains_distinct_inside_a_qualified_native_refusal() {
    for (source, expected) in [
        (DecodeError::NoBytes, "DECODE_FAILURE_NO_BYTES"),
        (DecodeError::Truncated, "DECODE_FAILURE_TRUNCATED"),
        (DecodeError::Invalid, "DECODE_FAILURE_INVALID"),
        (
            DecodeError::Encoding(InstructionEncodingError::Empty {
                offset: ByteCount::new(0),
            }),
            "DECODE_FAILURE_ENCODING",
        ),
    ] {
        check(
            &Refusal::Decode {
                address: VirtualAddress::new(u64::MAX),
                source,
            },
            &json!({"decode":{"address":u64::MAX.to_string(),"source":expected}}),
        );
    }
}
