//! Constructed internally tagged enums: the variant selected by the tag is constructed, then projected.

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
use precision_wire_model::{Projection, SourceModel};
use precision_wire_model_derive::{WireModel, WireSource};
use serde::{Deserialize, Serialize};

#[derive(Debug, PartialEq, Serialize, Deserialize, WireModel, WireSource)]
#[serde(rename_all = "snake_case")]
#[wire(view = ModeView)]
#[wire_source(error = ModeError, constructed, buffered_error = ModeBufferedError)]
enum Mode {
    Fast,
    Slow,
}

#[test]
fn constructed_external_inspection_classifies_unknown_variant() {
    use precision_project_format::ModelSourceError;
    use precision_wire_model::SourceFailureClass;

    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let document = SourceDocument::parse(br#""unknown""#, &memory).unwrap();
    let error = document
        .with_model::<Mode, Infallible>(&mut |_| Ok(ControlFlow::Continue(())))
        .unwrap_err();
    match error {
        ModelSourceError::Domain { source } => assert_eq!(
            Mode::classify_source_failure(&source),
            SourceFailureClass::SemanticRejection
        ),
        other => panic!("expected variant rejection, got {other:?}"),
    }
}

#[derive(Debug, PartialEq, Serialize, Deserialize, WireModel, WireSource)]
#[wire(view = SpanView)]
#[wire_source(error = SpanError, constructed, buffered_error = SpanBufferedError)]
struct Span {
    start: VirtualAddress,
    end: VirtualAddress,
}

#[derive(Debug, PartialEq, Serialize, Deserialize, WireModel, WireSource)]
#[serde(tag = "kind")]
#[wire(view = InnerView)]
#[wire_source(error = InnerError, constructed, buffered_error = InnerBufferedError)]
enum Inner {
    Plain,
    Tagged { value: VirtualAddress },
}

#[test]
fn constructed_internal_inspection_classifies_unknown_tag() {
    use precision_project_format::ModelSourceError;
    use precision_wire_model::SourceFailureClass;

    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let document = SourceDocument::parse(br#"{"kind":"unknown"}"#, &memory).unwrap();
    let error = document
        .with_model::<Inner, Infallible>(&mut |_| Ok(ControlFlow::Continue(())))
        .unwrap_err();
    match error {
        ModelSourceError::Domain { source } => assert_eq!(
            Inner::classify_source_failure(&source),
            SourceFailureClass::SemanticRejection
        ),
        other => panic!("expected tag rejection, got {other:?}"),
    }
}

#[derive(Debug, PartialEq, Serialize, Deserialize, WireModel, WireSource)]
#[serde(tag = "kind")]
#[wire(view = ShapeView)]
#[wire_source(error = ShapeError, constructed)]
enum Shape {
    Dot,
    Point {
        x: VirtualAddress,
        y: VirtualAddress,
    },
    Wrap {
        span: Span,
    },
    Link {
        namespace: precision_claims::NamespaceId,
    },
    Labelled {
        mode: Mode,
    },
    Nested {
        inner: Inner,
    },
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

#[test]
fn a_unit_variant_projects_the_record_of_the_value_it_built() {
    let expected = encode_record(&Shape::Dot).unwrap();
    assert_eq!(
        projected_record::<Shape>(br#"{"kind":"Dot"}"#),
        Ok(expected)
    );
}

#[test]
fn a_named_variant_projects_the_record_of_the_value_it_built() {
    let owned = Shape::Point {
        x: VirtualAddress::new(4096),
        y: VirtualAddress::new(512),
    };
    let expected = encode_record(&owned).unwrap();
    assert_eq!(
        projected_record::<Shape>(br#"{"kind":"Point","x":"4096","y":"512"}"#),
        Ok(expected)
    );
}

#[test]
fn an_unknown_tag_is_refused_by_the_tag_identifier() {
    let refusal = projected_record::<Shape>(br#"{"kind":"Line"}"#).unwrap_err();
    assert!(
        refusal.contains("Unknown"),
        "an unknown tag is refused, got {refusal}"
    );
}

#[test]
fn a_missing_member_of_the_selected_variant_is_refused() {
    let refusal = projected_record::<Shape>(br#"{"kind":"Point","x":"4096"}"#).unwrap_err();
    assert!(
        refusal.contains("Missing"),
        "a missing member of the variant is refused as missing, got {refusal}"
    );
}

#[test]
fn a_variant_field_of_a_constructed_struct_projects_through_its_buffered_construction() {
    let owned = Shape::Wrap {
        span: Span {
            start: VirtualAddress::new(4096),
            end: VirtualAddress::new(512),
        },
    };
    let expected = encode_record(&owned).unwrap();
    assert_eq!(
        projected_record::<Shape>(br#"{"kind":"Wrap","span":{"start":"4096","end":"512"}}"#),
        Ok(expected)
    );
}

#[test]
fn a_variant_field_of_the_namespace_identity_projects_its_record() {
    let namespace = precision_claims::NamespaceId::new(
        precision_binary_model::InputIdentity::of_content(b"recipe"),
    );
    let owned = Shape::Link { namespace };
    let expected = encode_record(&owned).unwrap();
    assert_eq!(projected_record::<Shape>(&expected), Ok(expected.clone()));
}

#[test]
fn an_external_unit_enum_projects_the_label_it_names() {
    let expected = encode_record(&Mode::Fast).unwrap();
    assert_eq!(projected_record::<Mode>(br#""fast""#), Ok(expected));
}

#[test]
fn a_buffered_external_unit_enum_projects_as_a_variant_field() {
    let owned = Shape::Labelled { mode: Mode::Slow };
    let expected = encode_record(&owned).unwrap();
    assert_eq!(
        projected_record::<Shape>(br#"{"kind":"Labelled","mode":"slow"}"#),
        Ok(expected)
    );
}

#[test]
fn an_unknown_external_label_is_refused() {
    let refusal = projected_record::<Mode>(br#""medium""#).unwrap_err();
    assert!(
        refusal.contains("Unknown"),
        "a label naming no variant is refused, got {refusal}"
    );
}

#[test]
fn a_variant_field_of_a_constructed_tagged_enum_projects_through_its_buffered_construction() {
    let tagged = Shape::Nested {
        inner: Inner::Tagged {
            value: VirtualAddress::new(4096),
        },
    };
    let expected = encode_record(&tagged).unwrap();
    assert_eq!(
        projected_record::<Shape>(br#"{"kind":"Nested","inner":{"kind":"Tagged","value":"4096"}}"#),
        Ok(expected)
    );
    let plain = Shape::Nested {
        inner: Inner::Plain,
    };
    let expected = encode_record(&plain).unwrap();
    assert_eq!(
        projected_record::<Shape>(br#"{"kind":"Nested","inner":{"kind":"Plain"}}"#),
        Ok(expected)
    );
}
