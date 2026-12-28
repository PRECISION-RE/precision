//! A set is validated as the array of its elements in strictly increasing order, with state of one element.

#![forbid(unsafe_code)]

use std::collections::BTreeSet;
use std::ops::ControlFlow;

use precision_project_format::{
    EmissionMode, StoredRootError, encode_record, validate_stored_root,
};
use precision_resource_bounds::ResourceBounds;
use precision_resource_bounds::ScopedMemory;
use precision_wire_model::{
    CollectionSourceError, InlineOrderedSetSource, OrderedSetModelError, ScalarSourceError,
    SourceModel,
};

fn verdict<M: SourceModel<Error = OrderedSetModelError<ScalarSourceError>>>(
    text: &[u8],
) -> Result<
    ControlFlow<()>,
    StoredRootError<
        precision_resource_bounds::ResourceBoundError,
        OrderedSetModelError<precision_wire_model::ScalarSourceError>,
    >,
> {
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    validate_stored_root::<M, _>(text, EmissionMode::Record, &memory)
}

#[test]
fn the_canonical_spelling_of_a_set_is_accepted() {
    let set: BTreeSet<u8> = [3, 1, 2].into();
    let text = encode_record(&set).unwrap();
    assert_eq!(text, b"[1,2,3]");
    assert!(matches!(
        verdict::<BTreeSet<u8>>(&text),
        Ok(ControlFlow::Continue(()))
    ));
    assert!(matches!(
        verdict::<BTreeSet<u8>>(b"[]"),
        Ok(ControlFlow::Continue(()))
    ));
}

#[test]
fn an_out_of_order_or_repeated_element_is_not_canonical_though_serde_reads_the_same_set() {
    for text in [&b"[2,1]"[..], b"[1,1]", b"[1,3,2]"] {
        assert!(serde_json::from_slice::<BTreeSet<u8>>(text).is_ok());
        assert!(
            matches!(
                verdict::<BTreeSet<u8>>(text),
                Err(StoredRootError::Model {
                    source: OrderedSetModelError::NotCanonical(_)
                })
            ),
            "{}",
            String::from_utf8_lossy(text)
        );
    }
}

#[test]
fn bounded_projection_preserves_order_validation_and_accepts_larger_sets() {
    type Inline = InlineOrderedSetSource<u8, 2>;
    for text in [&b"[]"[..], b"[1]", b"[1,2]", b"[1,2,3]"] {
        assert!(matches!(
            verdict::<Inline>(text),
            Ok(ControlFlow::Continue(()))
        ));
    }
    for text in [&b"[2,1]"[..], b"[1,2,2]", b"[2,1,3]"] {
        assert!(matches!(
            verdict::<Inline>(text),
            Err(StoredRootError::Model {
                source: OrderedSetModelError::NotCanonical(_)
            })
        ));
    }
    assert!(matches!(
        verdict::<Inline>(b"[2,1,256]"),
        Err(StoredRootError::Model {
            source: OrderedSetModelError::Elements(CollectionSourceError::Element { index: 2, .. })
        })
    ));
}

#[test]
fn a_document_that_is_no_array_or_holds_an_invalid_element_is_a_model_refusal() {
    for text in [&b"{}"[..], b"[256]", b"[\"a\"]"] {
        assert!(serde_json::from_slice::<BTreeSet<u8>>(text).is_err());
        assert!(
            matches!(
                verdict::<BTreeSet<u8>>(text),
                Err(StoredRootError::Model { .. })
            ),
            "{}",
            String::from_utf8_lossy(text)
        );
    }
}
