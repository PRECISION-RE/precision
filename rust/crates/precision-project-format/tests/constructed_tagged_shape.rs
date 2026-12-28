//! A constructed internally tagged enum whose variant is named Shape projects the record of the value it names.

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
use precision_wire_model::{
    Projection, SourceConstruction, SourceContext, SourceModel, SourceNode,
};
use precision_wire_model_derive::{WireModel, WireSource};
use serde::{Deserialize, Serialize};

#[derive(Debug, PartialEq, Serialize, Deserialize, WireModel, WireSource)]
#[serde(tag = "kind", rename_all = "snake_case")]
#[wire(view = TaggedShapeView)]
#[wire_source(error = TaggedShapeError, constructed, buffered_error = TaggedShapeBufferedError)]
enum TaggedShape {
    Dot,
    Shape { value: u8 },
}

#[test]
fn prior_typed_stop_precedes_unprepared_internal_source_refusal() {
    let context = SourceContext::refusing();
    let outcome = precision_wire_model::with_typed_failure_scope(|capture| {
        assert_eq!(capture.capture(), Ok(true));
        assert!(matches!(
            TaggedShape::construct_direct(
                &precision_wire_model::ModelOperation::raw(&context),
                SourceNode::Null
            ),
            Ok(ControlFlow::Break(()))
        ));
        assert!(matches!(
            TaggedShape::with_source(
                &precision_wire_model::ModelOperation::raw(&context),
                SourceNode::Null,
                &mut |_| panic!("stopped visitor")
            ),
            Ok(Projection::Stopped)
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

#[test]
fn a_variant_named_shape_projects_the_record_of_the_value_it_names() {
    for value in [TaggedShape::Dot, TaggedShape::Shape { value: 7 }] {
        let text = serde_json::to_string(&value).unwrap();
        assert_eq!(
            projected_record::<TaggedShape>(text.as_bytes()),
            Ok(encode_record(&value).unwrap()),
            "{text}"
        );
    }
}
