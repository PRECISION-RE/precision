//! Constructed value vocabulary: the name role and the return behaviour project the record of the value they name.

#![forbid(unsafe_code)]
#![expect(
    clippy::unwrap_used,
    reason = "the fixture values are valid by construction"
)]

use std::convert::Infallible;
use std::ops::ControlFlow;

use precision_claims::{NameRole, ReturnBehavior};
use precision_project_format::{
    ByteSink, EmissionMode, SourceDocument, emit_scoped, encode_record,
};
use precision_resource_bounds::ResourceBounds;
use precision_resource_bounds::ScopedMemory;
use precision_wire_model::{Projection, SourceModel};
use precision_wire_model_derive::{WireModel, WireSource};
use serde::{Deserialize, Serialize};

#[derive(Debug, PartialEq, Serialize, Deserialize, WireModel, WireSource)]
#[wire(view = NamingView)]
#[wire_source(error = NamingError, constructed, buffered_error = NamingBufferedError)]
struct Naming {
    role: NameRole,
}

#[derive(Debug, PartialEq, Serialize, Deserialize, WireModel, WireSource)]
#[wire(view = ReturningView)]
#[wire_source(error = ReturningError, constructed, buffered_error = ReturningBufferedError)]
struct Returning {
    behavior: ReturnBehavior,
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
fn every_name_role_projects_the_record_of_the_role_it_names() {
    for role in [NameRole::Primary, NameRole::Alias] {
        let value = Naming { role };
        let text = serde_json::to_string(&value).unwrap();
        assert_eq!(
            projected_record::<Naming>(text.as_bytes()),
            Ok(encode_record(&value).unwrap()),
            "{text}"
        );
    }
}

#[test]
fn every_return_behavior_projects_the_record_of_the_behavior_it_names() {
    for behavior in [ReturnBehavior::Returns, ReturnBehavior::DoesNotReturn] {
        let value = Returning { behavior };
        let text = serde_json::to_string(&value).unwrap();
        assert_eq!(
            projected_record::<Returning>(text.as_bytes()),
            Ok(encode_record(&value).unwrap()),
            "{text}"
        );
    }
}

#[test]
fn an_undeclared_name_role_is_refused() {
    assert!(projected_record::<Naming>(br#"{"role":"tertiary"}"#).is_err());
}

#[derive(Debug, PartialEq, Serialize, Deserialize, WireModel, WireSource)]
#[wire(view = LayoutView)]
#[wire_source(error = LayoutError, constructed, buffered_error = LayoutBufferedError)]
struct Layout {
    presence: precision_types::FieldPresence,
    list: precision_types::ParameterListKind,
}

#[test]
fn every_field_presence_and_parameter_list_projects_the_record_it_names() {
    use precision_types::{FieldPresence, ParameterListKind};
    for presence in [FieldPresence::Present, FieldPresence::Absent] {
        for list in [ParameterListKind::Fixed, ParameterListKind::Variadic] {
            let value = Layout { presence, list };
            let text = serde_json::to_string(&value).unwrap();
            assert_eq!(
                projected_record::<Layout>(text.as_bytes()),
                Ok(encode_record(&value).unwrap()),
                "{text}"
            );
        }
    }
}

#[derive(Debug, PartialEq, Serialize, Deserialize, WireModel, WireSource)]
#[wire(view = LabelledView)]
#[wire_source(error = LabelledError, constructed, buffered_error = LabelledBufferedError)]
struct Labelled {
    name: precision_claims::SymbolName,
    comment: precision_claims::CommentText,
}

#[test]
fn bounded_names_and_comments_project_the_record_of_the_text_they_hold() {
    use precision_claims::{CommentText, SymbolName};
    let value = Labelled {
        name: SymbolName::new("main").unwrap(),
        comment: CommentText::new("entry\nsecond line").unwrap(),
    };
    let text = serde_json::to_string(&value).unwrap();
    assert_eq!(
        projected_record::<Labelled>(text.as_bytes()),
        Ok(encode_record(&value).unwrap())
    );
}

#[test]
fn an_empty_symbol_name_is_refused_by_the_text_owner() {
    assert!(projected_record::<Labelled>(br#"{"name":"","comment":"entry"}"#).is_err());
}

#[derive(Debug, PartialEq, Serialize, Deserialize, WireModel, WireSource)]
#[wire(view = IdentifiedView)]
#[wire_source(error = IdentifiedError, constructed, buffered_error = IdentifiedBufferedError)]
struct Identified {
    type_id: precision_types::TypeId,
}

#[test]
fn a_type_identifier_projects_the_record_of_the_identifier_it_holds() {
    let value = Identified {
        type_id: "01".repeat(32).parse().unwrap(),
    };
    let text = serde_json::to_string(&value).unwrap();
    assert_eq!(
        projected_record::<Identified>(text.as_bytes()),
        Ok(encode_record(&value).unwrap())
    );
}
