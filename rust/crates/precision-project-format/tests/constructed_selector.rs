//! Constructed fact keys and read selectors: the canonical wire form of each projects the record of its value.

#![forbid(unsafe_code)]
#![expect(
    clippy::unwrap_used,
    reason = "the fixture values are valid by construction"
)]

use std::convert::Infallible;
use std::ops::ControlFlow;

use precision_binary_model::{FileOffset, ImageStage, InputIdentity, StageAddress, VirtualAddress};
use precision_claims::{Element, FactKey, FactKind, NamespaceId, ReadSelector};
use precision_project_format::{
    ByteSink, EmissionMode, SourceDocument, emit_scoped, encode_record,
};
use precision_resource_bounds::ResourceBounds;
use precision_resource_bounds::ScopedMemory;
use precision_wire_model::{Projection, SourceModel};
use precision_wire_model_derive::{WireModel, WireSource};
use serde::{Deserialize, Serialize};

#[derive(Debug, PartialEq, Serialize, Deserialize, WireModel, WireSource)]
#[wire(view = KeyedView)]
#[wire_source(error = KeyedError, constructed, buffered_error = KeyedBufferedError)]
struct Keyed {
    fact: FactKey,
}

#[derive(Debug, PartialEq, Serialize, Deserialize, WireModel, WireSource)]
#[wire(view = SelectingView)]
#[wire_source(error = SelectingError, constructed, buffered_error = SelectingBufferedError)]
struct Selecting {
    selector: ReadSelector,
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

fn element() -> Element {
    Element::new(
        InputIdentity::of_content(b"image"),
        StageAddress::FileImage(FileOffset::new(16)),
    )
}

#[test]
fn a_constructed_fact_key_projects_the_record_of_the_key_it_names() {
    let value = Keyed {
        fact: FactKey::builder()
            .element(element())
            .kind(FactKind::Name)
            .build(),
    };
    let text = serde_json::to_string(&value).unwrap();
    assert_eq!(
        projected_record::<Keyed>(text.as_bytes()),
        Ok(encode_record(&value).unwrap())
    );
}

/// Asserts that the canonical wire form of `selector` projects the record of the selector it names.
fn assert_selector_record(selector: ReadSelector) {
    let value = Selecting { selector };
    let text = serde_json::to_string(&value).unwrap();
    assert_eq!(
        projected_record::<Selecting>(text.as_bytes()),
        Ok(encode_record(&value).unwrap()),
        "{text}"
    );
}

#[test]
fn every_read_selector_form_projects_the_record_of_the_selector_it_names() {
    let input = InputIdentity::of_content(b"image");
    assert_selector_record(ReadSelector::Fact {
        fact: FactKey::builder()
            .element(element())
            .kind(FactKind::Name)
            .build(),
    });
    assert_selector_record(ReadSelector::Enumeration {
        input: None,
        stage: None,
        kind: FactKind::Name,
    });
    assert_selector_record(ReadSelector::Enumeration {
        input: Some(input),
        stage: Some(ImageStage::RuntimeImage),
        kind: FactKind::Comment,
    });
    assert_selector_record(ReadSelector::Unmapped {
        input,
        address: VirtualAddress::new(4096),
        mapping: InputIdentity::of_content(b"mapping"),
        kind: FactKind::Name,
    });
    assert_selector_record(ReadSelector::Upstream {
        namespace: NamespaceId::new(InputIdentity::of_content(b"recipe")),
    });
    assert_selector_record(ReadSelector::Selection);
    assert_selector_record(ReadSelector::Policy);
}

#[test]
fn a_read_selector_refuses_an_undeclared_query_tag() {
    let refusal =
        projected_record::<Selecting>(br#"{"selector":{"query":"unknown"}}"#).unwrap_err();
    assert!(
        refusal.contains("Unknown"),
        "an undeclared query is refused, got {refusal}"
    );
}
