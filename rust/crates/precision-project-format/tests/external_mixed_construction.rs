//! Constructed externally tagged enums with unit, newtype and named variants: the value built from the source
//! projects the record that serde's decoding of the same text gives.

#![forbid(unsafe_code)]
#![expect(
    clippy::unwrap_used,
    reason = "the fixture values are valid by construction"
)]

use std::convert::Infallible;
use std::ops::ControlFlow;

use precision_binary_model::VirtualAddress;
use precision_project_format::{
    ByteSink, EmissionMode, SourceDocument, emit_scoped, encode_record,
};
use precision_resource_bounds::ResourceBounds;
use precision_resource_bounds::ScopedMemory;
use precision_wire_model::{
    Projection, SourceConstruction, SourceContext, SourceModel, SourceNode,
};
use precision_wire_model_derive::{WireModel, WireSource};
use serde::{Deserialize, Serialize};

#[derive(Debug, PartialEq, Serialize, Deserialize, WireModel, WireSource)]
#[wire(view = CallView)]
#[wire_source(error = CallError, constructed, buffered_error = CallBufferedError)]
enum Call {
    Idle,
    Address(VirtualAddress),
    Span {
        start: VirtualAddress,
        end: VirtualAddress,
    },
}

#[derive(Debug, PartialEq, Serialize, Deserialize, WireModel, WireSource)]
#[wire(view = EnvelopeView)]
#[wire_source(error = EnvelopeError, constructed)]
struct Envelope {
    call: Call,
}

#[test]
fn prior_typed_stop_precedes_external_shape_validation() {
    let outcome = precision_wire_model::with_typed_failure_scope(|capture| {
        assert_eq!(capture.capture(), Ok(true));
        assert!(matches!(
            Call::construct_direct(
                &precision_wire_model::ModelOperation::raw(&SourceContext::refusing()),
                SourceNode::Null
            ),
            Ok(ControlFlow::Break(()))
        ));
        Err::<(), _>(std::io::Error::from(std::io::ErrorKind::Interrupted))
    });
    assert!(
        matches!(outcome, Err(precision_wire_model::TypedFailureBoundaryError::Operation(source)) if source.kind() == std::io::ErrorKind::Interrupted)
    );
}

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

/// The record serde gives the value that `text` decodes to, the oracle of every accepted form.
fn serde_record(text: &[u8]) -> Vec<u8> {
    let decoded: Call = serde_json::from_slice(text).unwrap();
    encode_record(&decoded).unwrap()
}

#[test]
fn a_unit_label_constructs_the_unit_variant_serde_decodes() {
    assert_eq!(
        projected_record::<Call>(br#""Idle""#),
        Ok(serde_record(br#""Idle""#))
    );
}

#[test]
fn a_newtype_object_constructs_the_newtype_variant_serde_decodes() {
    let text = br#"{"Address":"4096"}"#;
    assert_eq!(projected_record::<Call>(text), Ok(serde_record(text)));
}

#[test]
fn a_named_object_constructs_the_named_variant_serde_decodes() {
    let text = br#"{"Span":{"start":"4096","end":"512"}}"#;
    assert_eq!(projected_record::<Call>(text), Ok(serde_record(text)));
}

#[test]
fn a_null_payload_constructs_the_unit_variant_serde_decodes() {
    let text = br#"{"Idle":null}"#;
    assert_eq!(projected_record::<Call>(text), Ok(serde_record(text)));
}

#[test]
fn a_buffered_external_enum_constructs_as_a_struct_field() {
    let owned = Envelope {
        call: Call::Span {
            start: VirtualAddress::new(4096),
            end: VirtualAddress::new(512),
        },
    };
    let expected = encode_record(&owned).unwrap();
    assert_eq!(
        projected_record::<Envelope>(br#"{"call":{"Span":{"start":"4096","end":"512"}}}"#),
        Ok(expected)
    );
}

#[test]
fn a_label_naming_a_payload_variant_is_refused_as_missing_its_payload() {
    let refusal = projected_record::<Call>(br#""Address""#).unwrap_err();
    assert!(
        refusal.contains("MissingPayload"),
        "a label naming a payload variant is refused, got {refusal}"
    );
}

#[test]
fn a_non_null_payload_of_a_unit_variant_is_refused() {
    let refusal = projected_record::<Call>(br#"{"Idle":1}"#).unwrap_err();
    assert!(
        refusal.contains("UnitPayload"),
        "a unit variant with a payload is refused, got {refusal}"
    );
}

#[test]
fn an_unknown_variant_member_is_refused() {
    let refusal = projected_record::<Call>(br#"{"Line":null}"#).unwrap_err();
    assert!(
        refusal.contains("Unknown"),
        "a member naming no variant is refused, got {refusal}"
    );
}

#[test]
fn a_second_variant_member_is_refused() {
    let refusal = projected_record::<Call>(br#"{"Idle":null,"Address":"4096"}"#).unwrap_err();
    assert!(
        refusal.contains("UnexpectedMember"),
        "an extra member is refused, got {refusal}"
    );
}

#[test]
fn an_object_without_a_variant_member_is_refused() {
    let refusal = projected_record::<Call>(b"{}").unwrap_err();
    assert!(
        refusal.contains("MissingVariant"),
        "an object without a variant is refused, got {refusal}"
    );
}

#[test]
fn a_missing_field_of_a_named_payload_is_refused() {
    let refusal = projected_record::<Call>(br#"{"Span":{"start":"4096"}}"#).unwrap_err();
    assert!(
        refusal.contains("Missing"),
        "a named payload without its field is refused, got {refusal}"
    );
}

#[test]
fn an_invalid_newtype_payload_is_refused_with_its_payload_cause() {
    let refusal = projected_record::<Call>(br#"{"Address":"not-an-address"}"#).unwrap_err();
    assert!(
        refusal.contains("PayloadAddress"),
        "an invalid newtype payload names its variant, got {refusal}"
    );
}

#[test]
fn a_source_that_is_neither_text_nor_object_is_a_shape_refusal() {
    let refusal = projected_record::<Call>(b"[]").unwrap_err();
    assert!(
        refusal.contains("Shape") || refusal.contains("Mismatch"),
        "a sequence is refused by shape, got {refusal}"
    );
}
