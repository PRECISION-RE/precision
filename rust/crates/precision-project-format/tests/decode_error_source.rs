//! The decode error is constructed from its source: every branch of its serde text projects the record that
//! serde's decoding of the same text gives, through the mixed external shape and its encoding payload.

#![forbid(unsafe_code)]
#![expect(
    clippy::unwrap_used,
    reason = "the fixture texts are valid by construction"
)]

use std::convert::Infallible;
use std::ops::ControlFlow;

use precision_binary_model::DecodeError;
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

/// Asserts that `text` projects the record of the value serde decodes from it.
fn assert_text_constructs_the_serde_record(text: &str) {
    let decoded: DecodeError = serde_json::from_str(text).unwrap();
    let expected = encode_record(&decoded).unwrap();
    assert_eq!(
        projected_record::<DecodeError>(text.as_bytes()),
        Ok(expected),
        "the source of {text} projects the record serde decodes"
    );
}

#[test]
fn the_unit_labels_construct_their_variants() {
    assert_text_constructs_the_serde_record(r#""NoBytes""#);
    assert_text_constructs_the_serde_record(r#""Truncated""#);
    assert_text_constructs_the_serde_record(r#""Invalid""#);
}

#[test]
fn an_empty_encoded_field_constructs_through_its_encoding_payload() {
    assert_text_constructs_the_serde_record(r#"{"Encoding":{"Empty":{"offset":"3"}}}"#);
}

#[test]
fn an_overlap_of_encoded_fields_constructs_both_spans() {
    assert_text_constructs_the_serde_record(
        r#"{"Encoding":{"Overlap":{"first":{"offset":"0","length":"2"},"second":{"offset":"1","length":"2"}}}}"#,
    );
}

#[test]
fn an_architectural_width_violation_constructs_its_extent() {
    assert_text_constructs_the_serde_record(
        r#"{"Encoding":{"ArchitecturalWidth":{"offset":"0","length":"16"}}}"#,
    );
}

#[test]
fn a_unit_label_naming_the_payload_variant_is_refused() {
    let refusal = projected_record::<DecodeError>(br#""Encoding""#).unwrap_err();
    assert!(
        refusal.contains("MissingPayload"),
        "a label naming the payload variant is refused, got {refusal}"
    );
}

#[test]
fn an_unknown_variant_member_is_refused() {
    let refusal = projected_record::<DecodeError>(br#"{"Missing":null}"#).unwrap_err();
    assert!(
        refusal.contains("Unknown"),
        "a member naming no variant is refused, got {refusal}"
    );
}

#[test]
fn an_invalid_encoding_payload_is_refused_with_its_payload_cause() {
    let refusal =
        projected_record::<DecodeError>(br#"{"Encoding":{"Empty":{"offset":"x"}}}"#).unwrap_err();
    assert!(
        refusal.contains("PayloadEncoding"),
        "an invalid encoding payload names its variant, got {refusal}"
    );
}
