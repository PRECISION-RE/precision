//! Constructed named declarations: the owned value is built from validated members and projected from it.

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
#[wire(view = PairView)]
#[wire_source(error = PairError, constructed)]
struct Pair {
    first: u32,
    #[serde(default)]
    second: u32,
}

#[derive(Debug, PartialEq, Serialize, Deserialize, WireModel, WireSource)]
#[wire(view = CountView)]
#[wire_source(error = CountError, constructed)]
struct Count(u32);

#[test]
fn prior_typed_stop_precedes_constructed_object_shape_validation() {
    let outcome = precision_wire_model::with_typed_failure_scope(|capture| {
        assert_eq!(capture.capture(), Ok(true));
        assert!(matches!(
            Pair::construct_direct(
                &precision_wire_model::ModelOperation::raw(&SourceContext::refusing()),
                SourceNode::Null
            ),
            Ok(ControlFlow::Break(()))
        ));
        Err::<(), _>(std::io::Error::from(std::io::ErrorKind::Interrupted))
    });
    assert!(matches!(
        outcome,
        Err(precision_wire_model::TypedFailureBoundaryError::Operation(source))
            if source.kind() == std::io::ErrorKind::Interrupted
    ));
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
fn a_constructed_object_projects_the_record_of_the_value_it_built() {
    let owned = Pair {
        first: 1,
        second: 2,
    };
    let expected = encode_record(&owned).unwrap();
    assert_eq!(
        projected_record::<Pair>(br#"{"first":1,"second":2}"#),
        Ok(expected)
    );
}

#[test]
fn a_constructed_sequence_projects_the_same_record_as_the_object() {
    let owned = Pair {
        first: 3,
        second: 4,
    };
    let expected = encode_record(&owned).unwrap();
    assert_eq!(projected_record::<Pair>(b"[3,4]"), Ok(expected));
}

#[test]
fn a_defaulted_member_absent_from_the_source_takes_its_default_value() {
    let owned = Pair {
        first: 5,
        second: 0,
    };
    let expected = encode_record(&owned).unwrap();
    assert_eq!(projected_record::<Pair>(br#"{"first":5}"#), Ok(expected));
}

#[test]
fn a_required_member_absent_from_the_source_is_refused() {
    let refusal = projected_record::<Pair>(br#"{"second":2}"#).unwrap_err();
    assert!(
        refusal.contains("Missing"),
        "a required member is refused as missing, got {refusal}"
    );
}

#[test]
fn a_duplicate_member_is_refused() {
    let refusal = projected_record::<Pair>(br#"{"first":1,"first":2}"#).unwrap_err();
    assert!(
        refusal.contains("Members(Element { index: 1, source: Duplicate { field: \"first\" } })"),
        "a repeated member is refused by the declaration member pass, got {refusal}"
    );
}

#[test]
fn a_constructed_newtype_projects_the_record_of_its_inner_value() {
    let expected = encode_record(&Count(7)).unwrap();
    assert_eq!(projected_record::<Count>(b"7"), Ok(expected));
}

#[test]
fn a_constructed_newtype_refuses_an_inner_refusal_as_its_field() {
    let refusal = projected_record::<Count>(b"\"seven\"").unwrap_err();
    assert!(
        refusal.contains("Field"),
        "an inner refusal is reported as the newtype field, got {refusal}"
    );
}

#[test]
fn a_constructed_transparent_namespace_identity_projects_its_record() {
    let namespace = precision_claims::NamespaceId::new(
        precision_binary_model::InputIdentity::of_content(b"recipe"),
    );
    let record = encode_record(&namespace).unwrap();
    assert_eq!(
        projected_record::<precision_claims::NamespaceId>(&record),
        Ok(record.clone())
    );
}
