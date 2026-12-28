//! An internally tagged newtype variant's inner model receives the object without the tag member, as serde does.
#![forbid(unsafe_code)]
#![expect(
    clippy::unwrap_used,
    reason = "the fixture values are valid by construction"
)]

use std::convert::Infallible;
use std::ops::ControlFlow;

use precision_project_format::{
    ByteSink, EmissionMode, SourceDocument, emit_scoped, encode_record,
};
use precision_resource_bounds::ResourceBounds;
use precision_resource_bounds::ScopedMemory;
use precision_wire_model::{Projection, SourceModel};
use precision_wire_model_derive::{WireModel, WireSource};
use serde::{Deserialize, Serialize};

#[derive(Debug, PartialEq, Serialize, Deserialize, WireModel, WireSource)]
#[serde(deny_unknown_fields)]
#[wire(view = InnerView)]
#[wire_source(error = InnerError, constructed, buffered_error = InnerBufferedError)]
struct Inner {
    value: u8,
}

#[derive(Debug, PartialEq, Serialize, Deserialize, WireModel, WireSource)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
#[wire(view = TaggedView)]
#[wire_source(error = TaggedError, buffered_error = TaggedBufferedError)]
enum Tagged {
    Plain(Inner),
    Other { flag: u8 },
}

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
fn an_internally_tagged_newtype_projects_the_record_serde_owns() {
    let text = r#"{"kind":"plain","value":7}"#;
    let owned: Tagged = serde_json::from_str(text).unwrap();
    assert_eq!(
        projected_record::<Tagged>(text.as_bytes()),
        Ok(encode_record(&owned).unwrap())
    );
}

#[derive(Debug, PartialEq, Serialize, Deserialize, WireModel, WireSource)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
#[wire(view = BuiltView)]
#[wire_source(error = BuiltError, constructed, buffered_error = BuiltBufferedError)]
enum Built {
    Plain(Inner),
    Other { flag: u8 },
}

#[test]
fn a_constructed_internally_tagged_newtype_builds_the_value_serde_owns() {
    let text = r#"{"kind":"plain","value":7}"#;
    let owned: Built = serde_json::from_str(text).unwrap();
    assert_eq!(
        projected_record::<Built>(text.as_bytes()),
        Ok(encode_record(&owned).unwrap())
    );
}

#[test]
fn a_constructed_newtype_refuses_an_unknown_inner_member_as_serde_does() {
    let text = r#"{"kind":"plain","value":7,"extra":1}"#;
    assert!(serde_json::from_str::<Built>(text).is_err());
    assert!(projected_record::<Built>(text.as_bytes()).is_err());
}

#[test]
fn a_constructed_second_variant_is_unaffected_by_the_newtype_arm() {
    let text = r#"{"kind":"other","flag":1}"#;
    let owned: Built = serde_json::from_str(text).unwrap();
    assert_eq!(
        projected_record::<Built>(text.as_bytes()),
        Ok(encode_record(&owned).unwrap())
    );
}
