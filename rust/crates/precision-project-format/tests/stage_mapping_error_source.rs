//! The stage mapping error is constructed from its source: every branch the serde text of the value names
//! projects the record that the owned value gives.

#![forbid(unsafe_code)]
#![expect(
    clippy::unwrap_used,
    reason = "the fixture ranges and offsets are valid by construction"
)]

use std::convert::Infallible;
use std::ops::ControlFlow;

use precision_binary_model::{AddressRange, FileOffset, StageMappingError, VirtualAddress};
use precision_project_format::{
    ByteSink, EmissionMode, SourceDocument, emit_scoped, encode_record,
};
use precision_resource_bounds::ResourceBounds;
use precision_resource_bounds::ScopedMemory;
use precision_wire_model::{Projection, SourceModel};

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

/// Asserts that the source of the serde text of `owned` projects the record of `owned`.
fn assert_serde_text_constructs_the_owned_record(owned: &StageMappingError) {
    let text = serde_json::to_string(owned).unwrap();
    let expected = encode_record(owned).unwrap();
    assert_eq!(
        projected_record::<StageMappingError>(text.as_bytes()),
        Ok(expected),
        "the source of {text} projects the record of the owned value"
    );
}

#[test]
fn the_unit_branch_constructs_from_its_label() {
    assert_serde_text_constructs_the_owned_record(&StageMappingError::EmptySegment);
}

#[test]
fn the_decimal_named_branch_constructs_its_fields() {
    assert_serde_text_constructs_the_owned_record(&StageMappingError::SegmentLengthMismatch {
        file_length: 4096,
        runtime_length: 8192,
    });
}

#[test]
fn the_address_range_named_branch_constructs_its_ranges() {
    let first = AddressRange::builder()
        .start(FileOffset::new(0x400))
        .length(0x100)
        .build()
        .unwrap();
    let second = AddressRange::builder()
        .start(FileOffset::new(0x480))
        .length(0x80)
        .build()
        .unwrap();
    assert_serde_text_constructs_the_owned_record(&StageMappingError::OverlappingFileRanges {
        first,
        second,
    });
}

#[test]
fn the_address_branch_constructs_its_address() {
    assert_serde_text_constructs_the_owned_record(
        &StageMappingError::RuntimeAddressOutsideMappedRanges {
            address: VirtualAddress::new(0x0040_1000),
        },
    );
}

#[test]
fn the_file_offset_branch_constructs_its_offset() {
    assert_serde_text_constructs_the_owned_record(
        &StageMappingError::FileOffsetOutsideMappedRanges {
            offset: FileOffset::new(0x400),
        },
    );
}

#[test]
fn a_named_branch_missing_a_field_is_refused() {
    let refusal = projected_record::<StageMappingError>(
        br#"{"SegmentLengthMismatch":{"file_length":"4096"}}"#,
    )
    .unwrap_err();
    assert!(
        refusal.contains("Missing"),
        "a named branch without its runtime length is refused, got {refusal}"
    );
}

#[test]
fn a_unit_label_naming_a_named_branch_is_refused() {
    let refusal = projected_record::<StageMappingError>(br#""SegmentLengthMismatch""#).unwrap_err();
    assert!(
        refusal.contains("MissingPayload"),
        "a label naming a named branch is refused, got {refusal}"
    );
}
