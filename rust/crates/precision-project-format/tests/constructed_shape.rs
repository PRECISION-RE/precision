//! Constructed type shapes: each variant projects the record of the shape its wire form names, directly and buffered.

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
use precision_types::TypeShape;
use precision_wire_model::{Projection, SourceModel};
use precision_wire_model_derive::{WireModel, WireSource};
use serde::{Deserialize, Serialize};

#[derive(Debug, PartialEq, Serialize, Deserialize, WireModel, WireSource)]
#[wire(view = ShapedView)]
#[wire_source(error = ShapedError, constructed, buffered_error = ShapedBufferedError)]
struct Shaped {
    shape: TypeShape,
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
fn each_listed_type_shape_projects_the_record_of_the_shape_it_names() {
    let pointer = format!(r#"{{"kind":"pointer","target":"{}"}}"#, "01".repeat(32));
    for shape_text in [
        r#"{"kind":"primitive","encoding":"signed_integer"}"#.to_owned(),
        pointer,
        r#"{"kind":"function"}"#.to_owned(),
        format!(
            r#"{{"kind":"reference","target":"{t}","category":"lvalue"}}"#,
            t = "02".repeat(32)
        ),
        format!(
            r#"{{"kind":"array","element":"{t}","extent":{{"kind":"unknown"}}}}"#,
            t = "03".repeat(32)
        ),
        r#"{"kind":"record","category":"class"}"#.to_owned(),
        format!(
            r#"{{"kind":"qualified","target":"{t}","qualifier":"const"}}"#,
            t = "04".repeat(32)
        ),
        r#"{"kind":"enumeration"}"#.to_owned(),
    ] {
        let shape: TypeShape = serde_json::from_str(&shape_text).unwrap();
        let value = Shaped { shape };
        let text = format!(r#"{{"shape":{shape_text}}}"#);
        assert_eq!(
            projected_record::<Shaped>(text.as_bytes()),
            Ok(encode_record(&value).unwrap()),
            "{text}"
        );
    }
}
