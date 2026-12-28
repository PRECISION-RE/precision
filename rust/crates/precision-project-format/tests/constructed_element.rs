//! Constructed elements: an address element and an element are constructed through their forms, then projected.

#![forbid(unsafe_code)]
#![expect(
    clippy::unwrap_used,
    reason = "the fixture values are valid by construction"
)]

use std::convert::Infallible;
use std::ops::ControlFlow;

use precision_binary_model::{FileOffset, InputIdentity, StageAddress};
use precision_claims::{AddressElement, Element};
use precision_project_format::{
    ByteSink, EmissionMode, SourceDocument, emit_scoped, encode_record,
};
use precision_resource_bounds::ResourceBounds;
use precision_resource_bounds::ScopedMemory;
use precision_types::TypeId;
use precision_wire_model::{Projection, SourceModel};
use precision_wire_model_derive::{WireModel, WireSource};
use serde::{Deserialize, Serialize};

#[derive(Debug, PartialEq, Serialize, Deserialize, WireModel, WireSource)]
#[wire(view = HolderView)]
#[wire_source(error = HolderError, constructed, buffered_error = HolderBufferedError)]
struct Holder {
    address: AddressElement,
}

#[derive(Debug, PartialEq, Serialize, Deserialize, WireModel, WireSource)]
#[wire(view = PinnedView)]
#[wire_source(error = PinnedError, constructed, buffered_error = PinnedBufferedError)]
struct Pinned {
    element: Element,
}

#[derive(Debug, PartialEq, Serialize, Deserialize, WireModel, WireSource)]
#[wire(view = WrapperView)]
#[wire_source(error = WrapperError, constructed, buffered_error = WrapperBufferedError)]
struct Wrapper {
    pinned: Pinned,
}

/// Projects the constructed value of `text` as `Declared` and returns its canonical record emission.
fn projected_record<Declared: SourceModel>(text: &[u8]) -> Result<Vec<u8>, String> {
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let document = SourceDocument::parse(text, &memory).map_err(|error| format!("{error:?}"))?;
    let mut emitted = Vec::new();
    // The result is consumed here: a refusal keeps its diagnostics charged for as long as it lives.
    let outcome = document
        .with_model::<Declared, Infallible>(&mut |value| {
            let mut output = ByteSink::default();
            emit_scoped(value, EmissionMode::Record, &mut output).unwrap();
            emitted = output.into_bytes();
            Ok(ControlFlow::Continue(()))
        })
        .map_err(|error| format!("{error:?}"));
    assert_eq!(memory.retained_bytes(), 0);
    match outcome {
        Ok(Projection::Completed) => Ok(emitted),
        Ok(Projection::Stopped) => Err("projection stopped".to_owned()),
        Err(error) => Err(error),
    }
}

/// The wire object of an address element: its input and its stage address.
fn address_object(input: InputIdentity) -> String {
    format!(r#"{{"input":"{input}","address":{{"stage":"file_image","address":"0"}}}}"#)
}

/// The wire object of a type element: its type identifier.
fn type_object(type_id: TypeId) -> String {
    format!(r#"{{"type_id":"{type_id}"}}"#)
}

fn address_element(input: InputIdentity) -> AddressElement {
    AddressElement::builder()
        .input(input)
        .address(StageAddress::FileImage(FileOffset::new(0)))
        .build()
}

fn type_id() -> TypeId {
    "01".repeat(32).parse().unwrap()
}

#[test]
fn a_constructed_address_element_projects_the_record_it_built() {
    let input = InputIdentity::of_content(b"image");
    let expected = encode_record(&Holder {
        address: address_element(input),
    })
    .unwrap();
    let text = format!(r#"{{"address":{}}}"#, address_object(input));
    assert_eq!(projected_record::<Holder>(text.as_bytes()), Ok(expected));
}

#[test]
fn a_constructed_address_form_element_projects_the_record_it_built() {
    let input = InputIdentity::of_content(b"image");
    let expected = encode_record(&Pinned {
        element: Element::new(input, StageAddress::FileImage(FileOffset::new(0))),
    })
    .unwrap();
    let text = format!(r#"{{"element":{}}}"#, address_object(input));
    assert_eq!(projected_record::<Pinned>(text.as_bytes()), Ok(expected));
}

#[test]
fn a_constructed_type_form_element_projects_the_record_it_built() {
    let expected = encode_record(&Pinned {
        element: Element::Type { type_id: type_id() },
    })
    .unwrap();
    let text = format!(r#"{{"element":{}}}"#, type_object(type_id()));
    assert_eq!(projected_record::<Pinned>(text.as_bytes()), Ok(expected));
}

#[test]
fn elements_nested_in_a_constructed_declaration_project_through_their_buffered_construction() {
    let input = InputIdentity::of_content(b"image");
    let address = Wrapper {
        pinned: Pinned {
            element: Element::new(input, StageAddress::FileImage(FileOffset::new(0))),
        },
    };
    let text = format!(r#"{{"pinned":{{"element":{}}}}}"#, address_object(input));
    assert_eq!(
        projected_record::<Wrapper>(text.as_bytes()),
        Ok(encode_record(&address).unwrap())
    );
    let typed = Wrapper {
        pinned: Pinned {
            element: Element::Type { type_id: type_id() },
        },
    };
    let text = format!(r#"{{"pinned":{{"element":{}}}}}"#, type_object(type_id()));
    assert_eq!(
        projected_record::<Wrapper>(text.as_bytes()),
        Ok(encode_record(&typed).unwrap())
    );
}

#[test]
fn an_element_matching_neither_form_is_refused() {
    let refusal = projected_record::<Pinned>(br#"{"element":{}}"#).unwrap_err();
    assert!(
        refusal.contains("Neither"),
        "an element matching neither form is refused, got {refusal}"
    );
}
