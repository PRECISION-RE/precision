//! Constructed quantities: each decimal quantity projects the record of the quantity it names, directly and buffered.

#![forbid(unsafe_code)]
#![expect(
    clippy::unwrap_used,
    reason = "the fixture values are valid by construction"
)]

use std::convert::Infallible;
use std::ops::ControlFlow;

use precision_binary_model::{BitCount, ByteCount, ElementCount};
use precision_project_format::{
    ByteSink, EmissionMode, SourceDocument, emit_scoped, encode_record,
};
use precision_resource_bounds::ResourceBounds;
use precision_resource_bounds::ScopedMemory;
use precision_wire_model::{Projection, SourceModel};
use precision_wire_model_derive::{WireModel, WireSource};
use serde::{Deserialize, Serialize};

#[derive(Debug, PartialEq, Serialize, Deserialize, WireModel, WireSource)]
#[wire(view = SizesView)]
#[wire_source(error = SizesError, constructed, buffered_error = SizesBufferedError)]
struct Sizes {
    bits: BitCount,
    bytes: ByteCount,
    elements: ElementCount,
}

#[derive(Debug, PartialEq, Serialize, Deserialize, WireModel, WireSource)]
#[wire(view = SizedView)]
#[wire_source(error = SizedError, constructed, buffered_error = SizedBufferedError)]
struct Sized {
    sizes: Sizes,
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

fn sizes() -> Sizes {
    Sizes {
        bits: BitCount::new(64),
        bytes: ByteCount::new(u64::MAX),
        elements: ElementCount::new(0),
    }
}

#[test]
fn constructed_quantities_project_the_record_of_the_quantities_they_name() {
    let value = sizes();
    let text = serde_json::to_string(&value).unwrap();
    assert_eq!(
        projected_record::<Sizes>(text.as_bytes()),
        Ok(encode_record(&value).unwrap())
    );
}

#[test]
fn quantities_nested_in_a_constructed_declaration_project_through_their_buffered_construction() {
    let value = Sized { sizes: sizes() };
    let text = serde_json::to_string(&value).unwrap();
    assert_eq!(
        projected_record::<Sized>(text.as_bytes()),
        Ok(encode_record(&value).unwrap())
    );
}

#[test]
fn a_non_decimal_quantity_is_refused() {
    assert!(projected_record::<Sizes>(br#"{"bits":"01","bytes":"1","elements":"0"}"#).is_err());
    assert!(projected_record::<Sizes>(br#"{"bits":"1","bytes":"-1","elements":"0"}"#).is_err());
}
