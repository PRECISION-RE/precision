//! Generic declarations with explicit construction and borrowed source projection.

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
use precision_wire_model::{Projection, SourceModel};
use precision_wire_model_derive::{WireModel, WireSource};
use serde::{Deserialize, Serialize};

#[derive(Debug, PartialEq, Serialize, Deserialize, WireModel, WireSource)]
#[wire(view = PairView)]
#[wire_source(error = PairError, constructed)]
struct Pair<T> {
    first: T,
    #[serde(default)]
    second: u32,
}

#[derive(Debug, PartialEq, Serialize, Deserialize, WireModel, WireSource)]
#[wire(view = BorrowedPairView)]
#[wire_source(error = BorrowedPairError, constructed, borrowed, buffered_error = BufferedBorrowedPairError)]
struct BorrowedPair<T> {
    first: T,
    #[serde(default)]
    second: u32,
}

#[derive(Debug, PartialEq, Serialize, Deserialize, WireModel, WireSource)]
#[wire(view = ConstructedHolderView)]
#[wire_source(error = ConstructedHolderError, constructed, buffered_error = BufferedConstructedHolderError)]
struct ConstructedHolder {
    value: BorrowedPair<u8>,
}

#[derive(Debug, PartialEq, Serialize, Deserialize, WireModel, WireSource)]
#[serde(tag = "kind")]
#[wire(view = BorrowedInternalView)]
#[wire_source(error = BorrowedInternalError, constructed, borrowed, buffered_error = BufferedBorrowedInternalError)]
enum BorrowedInternal {
    Unit,
    Named {
        #[wire_source(model = BorrowedPair<u8>)]
        value: BorrowedPair<u8>,
    },
    Child(BorrowedPair<u8>),
}

#[derive(Debug, PartialEq, Serialize, Deserialize, WireModel, WireSource)]
#[wire(view = ConstructedInternalHolderView)]
#[wire_source(error = ConstructedInternalHolderError, constructed, buffered_error = BufferedConstructedInternalHolderError)]
struct ConstructedInternalHolder {
    value: BorrowedInternal,
}

/// Projects `text` as `Declared` and returns its canonical record emission.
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
fn a_generic_constructed_object_projects_the_record_of_the_value_it_built() {
    let owned = Pair {
        first: 7_u8,
        second: 2,
    };
    let text = serde_json::to_string(&owned).unwrap();
    assert_eq!(
        projected_record::<Pair<u8>>(text.as_bytes()),
        Ok(encode_record(&owned).unwrap())
    );
}

#[test]
fn a_generic_member_refused_by_its_own_model_refuses_the_declaration() {
    // Three hundred is not a u8: the declared member refuses it through its own model.
    assert!(projected_record::<Pair<u8>>(br#"{"first":300,"second":2}"#).is_err());
}

#[test]
fn a_generic_member_admitted_by_its_own_model_is_constructed_in_the_declared_order() {
    let text = br#"{"second":2,"first":7}"#;
    let owned = Pair {
        first: 7_u8,
        second: 2,
    };
    assert_eq!(
        projected_record::<Pair<u8>>(text),
        Ok(encode_record(&owned).unwrap())
    );
}

#[test]
fn a_borrowed_generic_projection_keeps_both_explicit_construction_entrances() {
    use precision_wire_model::Buffered;

    let pair = BorrowedPair {
        first: 7_u8,
        second: 2,
    };
    let expected_pair = encode_record(&pair).unwrap();
    let holder = ConstructedHolder { value: pair };
    let expected_holder = encode_record(&holder).unwrap();
    for source in [br#"{"second":2,"first":7}"#.as_slice(), b"[7,2]"] {
        assert_eq!(
            projected_record::<BorrowedPair<u8>>(source),
            Ok(expected_pair.clone())
        );
        assert_eq!(
            projected_record::<Buffered<BorrowedPair<u8>>>(source),
            Ok(expected_pair.clone())
        );
    }
    let source = br#"{"value":{"second":2,"first":7}}"#;
    assert_eq!(
        projected_record::<ConstructedHolder>(source),
        Ok(expected_holder.clone())
    );
    assert_eq!(
        projected_record::<Buffered<ConstructedHolder>>(source),
        Ok(expected_holder)
    );
}

#[test]
fn borrowed_internal_variants_keep_both_explicit_construction_entrances() {
    use precision_wire_model::Buffered;

    for value in [
        BorrowedInternal::Unit,
        BorrowedInternal::Named {
            value: BorrowedPair {
                first: 7,
                second: 2,
            },
        },
        BorrowedInternal::Child(BorrowedPair {
            first: 7,
            second: 2,
        }),
    ] {
        let expected = encode_record(&value).unwrap();
        assert_eq!(
            projected_record::<BorrowedInternal>(&expected),
            Ok(expected.clone())
        );
        assert_eq!(
            projected_record::<Buffered<BorrowedInternal>>(&expected),
            Ok(expected)
        );
        let holder = ConstructedInternalHolder { value };
        let expected = encode_record(&holder).unwrap();
        assert_eq!(
            projected_record::<ConstructedInternalHolder>(&expected),
            Ok(expected.clone())
        );
        assert_eq!(
            projected_record::<Buffered<ConstructedInternalHolder>>(&expected),
            Ok(expected)
        );
    }
}
