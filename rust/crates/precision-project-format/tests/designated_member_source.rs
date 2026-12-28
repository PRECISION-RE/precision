//! Designated member extraction: a keyed member is constructed from a validated element through its own model.

#![forbid(unsafe_code)]
#![expect(
    clippy::unwrap_used,
    reason = "the fixture values are valid by construction"
)]

use std::ops::ControlFlow;

use precision_binary_model::InputIdentity;
use precision_claims::NamespaceId;
use precision_project_format::{SourceDocument, encode_record};
use precision_resource_bounds::ResourceBounds;
use precision_resource_bounds::ScopedMemory;
use precision_wire_model_derive::{WireModel, WireSource};
use serde::{Deserialize, Serialize};

#[derive(Debug, PartialEq, Serialize, Deserialize, WireModel, WireSource)]
#[wire(view = EntryView)]
#[wire_source(error = EntryError, key = namespace)]
struct Entry {
    label: u32,
    namespace: NamespaceId,
}

/// Extracts the designated namespace of the root element of `text`.
fn namespace_of(text: &[u8]) -> Result<NamespaceId, String> {
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let document = SourceDocument::parse(text, &memory).map_err(|error| format!("{error:?}"))?;
    let mut extracted = None;
    let outcome = document.project(&mut |context, node| {
        match Entry::namespace_from_source(context, node) {
            Ok(ControlFlow::Continue(namespace)) => extracted = Some(Ok(namespace)),
            Ok(ControlFlow::Break(())) => return ControlFlow::Break(()),
            Err(error) => extracted = Some(Err(format!("{error:?}"))),
        }
        ControlFlow::Continue(())
    });
    assert_eq!(memory.retained_bytes(), 0);
    outcome.map_err(|error| format!("{error:?}"))?;
    extracted.unwrap()
}

#[test]
fn the_designated_member_is_constructed_from_its_element() {
    let namespace = NamespaceId::new(InputIdentity::of_content(b"recipe"));
    let record = encode_record(&Entry {
        label: 1,
        namespace,
    })
    .unwrap();
    assert_eq!(namespace_of(&record), Ok(namespace));
}

#[test]
fn a_missing_designated_member_is_refused() {
    let refusal = namespace_of(br#"{"label":1}"#).unwrap_err();
    assert!(
        refusal.contains("Missing"),
        "a missing designated member is refused as missing, got {refusal}"
    );
}

#[test]
fn a_malformed_designated_member_is_refused_by_its_own_model() {
    let refusal = namespace_of(br#"{"label":1,"namespace":"not-a-digest"}"#).unwrap_err();
    assert!(
        refusal.contains("Field"),
        "a malformed designated member is refused as its field, got {refusal}"
    );
}

#[test]
fn designated_member_preserves_the_typed_field_failure() {
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let document =
        SourceDocument::parse(br#"{"label":1,"namespace":"not-a-digest"}"#, &memory).unwrap();
    let mut observed = false;
    let projected = document.project(&mut |context, node| {
        observed = matches!(
            Entry::namespace_from_source(context, node),
            Err(precision_wire_model::ObjectModelError::Members(
                precision_wire_model::CollectionSourceError::Element {
                    source: EntryError::Field1 { .. },
                    ..
                }
            ))
        );
        ControlFlow::Break(())
    });
    assert!(matches!(
        projected,
        Ok(precision_wire_model::Projection::Stopped)
    ));
    assert!(observed);
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn prior_typed_stop_prevents_designated_member_work() {
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let document =
        SourceDocument::parse(br#"{"label":1,"namespace":"not-a-digest"}"#, &memory).unwrap();
    let mut observed = false;
    let projected = document.project(&mut |context, node| {
        let boundary = precision_wire_model::with_typed_failure_scope(|capture| {
            assert_eq!(capture.capture(), Ok(true));
            observed = matches!(Entry::namespace_from_source(context, node), Ok(ControlFlow::Break(())));
            Err::<(), _>(std::io::Error::from(std::io::ErrorKind::Interrupted))
        });
        assert!(matches!(boundary, Err(precision_wire_model::TypedFailureBoundaryError::Operation(source)) if source.kind() == std::io::ErrorKind::Interrupted));
        ControlFlow::Break(())
    });
    assert!(matches!(
        projected,
        Ok(precision_wire_model::Projection::Stopped)
    ));
    assert!(observed);
    assert_eq!(memory.retained_bytes(), 0);
}
