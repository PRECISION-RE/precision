//! Constructed switch layouts: the record of a layout equals the owned layout's record; the layout rules refuse the rest.

#![forbid(unsafe_code)]
#![expect(
    clippy::unwrap_used,
    reason = "the fixture values are valid by construction"
)]

use std::convert::Infallible;
use std::ops::ControlFlow;

use precision_claims::SwitchLayout;
use precision_project_format::{
    ByteSink, EmissionMode, SourceDocument, emit_scoped, encode_record,
};
use precision_resource_bounds::ResourceBounds;
use precision_resource_bounds::ScopedMemory;
use precision_wire_model::{Projection, SourceModel};
use precision_wire_model_derive::{WireModel, WireSource};
use serde::{Deserialize, Serialize};

#[derive(Debug, PartialEq, Serialize, Deserialize, WireModel, WireSource)]
#[wire(view = SwitchedView)]
#[wire_source(error = SwitchedError, constructed, buffered_error = SwitchedBufferedError)]
struct Switched {
    layout: SwitchLayout,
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

const LAYOUT: &str = r#"{"storage":{"stage":"file_image","range":{"start":"16","length":"8"}},"entry_size":"4","encoding":{"kind":"absolute"}}"#;

#[test]
fn a_constructed_switch_layout_projects_the_record_of_the_owned_layout() {
    let layout: SwitchLayout = serde_json::from_str(LAYOUT).unwrap();
    let value = Switched { layout };
    let text = format!(r#"{{"layout":{LAYOUT}}}"#);
    assert_eq!(
        projected_record::<Switched>(text.as_bytes()),
        Ok(encode_record(&value).unwrap())
    );
}

#[test]
fn a_zero_entry_size_and_a_partial_entry_are_refused_by_the_layout_owner() {
    let zero = LAYOUT.replace(r#""entry_size":"4""#, r#""entry_size":"0""#);
    let partial = LAYOUT.replace(r#""entry_size":"4""#, r#""entry_size":"3""#);
    assert!(projected_record::<Switched>(format!(r#"{{"layout":{zero}}}"#).as_bytes()).is_err());
    assert!(projected_record::<Switched>(format!(r#"{{"layout":{partial}}}"#).as_bytes()).is_err());
}
