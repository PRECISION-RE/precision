//! Constructed sequences: each element is constructed once, in input order, and the record is the one of the value.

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
#[wire(view = GatheredView)]
#[wire_source(error = GatheredError, constructed, buffered_error = GatheredBufferedError)]
struct Gathered {
    addresses: Vec<VirtualAddress>,
}

#[derive(Debug, PartialEq, Serialize, Deserialize, WireModel, WireSource)]
#[wire(view = OuterView)]
#[wire_source(error = OuterError, constructed, buffered_error = OuterBufferedError)]
struct Outer {
    gathered: Gathered,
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

fn gathered() -> Gathered {
    Gathered {
        addresses: vec![VirtualAddress::new(4096), VirtualAddress::new(512)],
    }
}

#[test]
fn a_constructed_sequence_projects_the_record_of_the_elements_it_built() {
    let value = gathered();
    let text = serde_json::to_string(&value).unwrap();
    assert_eq!(
        projected_record::<Gathered>(text.as_bytes()),
        Ok(encode_record(&value).unwrap())
    );
}

#[test]
fn an_empty_constructed_sequence_projects_the_record_of_the_empty_value() {
    let value = Gathered {
        addresses: Vec::new(),
    };
    let text = serde_json::to_string(&value).unwrap();
    assert_eq!(
        projected_record::<Gathered>(text.as_bytes()),
        Ok(encode_record(&value).unwrap())
    );
}

#[test]
fn a_sequence_nested_in_a_constructed_declaration_projects_through_its_buffered_construction() {
    let value = Outer {
        gathered: gathered(),
    };
    let text = serde_json::to_string(&value).unwrap();
    assert_eq!(
        projected_record::<Outer>(text.as_bytes()),
        Ok(encode_record(&value).unwrap())
    );
}

#[test]
fn a_non_sequence_or_an_invalid_element_is_refused() {
    assert!(projected_record::<Gathered>(br#"{"addresses":"4096"}"#).is_err());
    assert!(projected_record::<Gathered>(br#"{"addresses":["not-a-number"]}"#).is_err());
}
