//! Constructed integer values: each canonical signed integer projects the record of the integer it names, directly and buffered.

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
use precision_types::IntegerValue;
use precision_wire_model::{Projection, SourceModel};
use precision_wire_model_derive::{WireModel, WireSource};
use serde::{Deserialize, Serialize};

#[derive(Debug, PartialEq, Serialize, Deserialize, WireModel, WireSource)]
#[wire(view = IntegersView)]
#[wire_source(error = IntegersError, constructed, buffered_error = IntegersBufferedError)]
struct Integers {
    smallest: IntegerValue,
    boundary: IntegerValue,
    zero: IntegerValue,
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
fn canonical_integers_project_the_record_of_the_integers_they_hold() {
    let value = Integers {
        smallest: IntegerValue::from_signed_bytes_be(&[0x80]),
        boundary: IntegerValue::from_signed_bytes_be(&[0x00, 0x80]),
        zero: IntegerValue::from_signed_bytes_be(&[0x00]),
    };
    let text = serde_json::to_string(&value).unwrap();
    assert_eq!(
        projected_record::<Integers>(text.as_bytes()),
        Ok(encode_record(&value).unwrap())
    );
}

#[test]
fn a_redundant_sign_extension_is_refused_by_the_canonical_owner() {
    assert!(
        projected_record::<Integers>(br#"{"smallest":[0,127],"boundary":[0,128],"zero":[0]}"#)
            .is_err()
    );
}
