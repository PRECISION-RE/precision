//! Constructed assertion vocabulary: membership, set extent and reference assertion project their records.

#![forbid(unsafe_code)]
#![expect(
    clippy::unwrap_used,
    reason = "the fixture values are valid by construction"
)]

use std::convert::Infallible;
use std::ops::ControlFlow;

use precision_binary_model::{StageAddress, VirtualAddress};
use precision_claims::{
    CrossReference, CrossReferenceKind, Membership, ReferenceAssertion, SetExtent,
};
use precision_project_format::{
    ByteSink, EmissionMode, SourceDocument, emit_scoped, encode_record,
};
use precision_resource_bounds::ResourceBounds;
use precision_resource_bounds::ScopedMemory;
use precision_wire_model::{Projection, SourceModel};
use precision_wire_model_derive::{WireModel, WireSource};
use serde::{Deserialize, Serialize};

#[derive(Debug, PartialEq, Serialize, Deserialize, WireModel, WireSource)]
#[wire(view = MembershipHolderView)]
#[wire_source(error = MembershipHolderError, constructed, buffered_error = MembershipHolderBufferedError)]
struct MembershipHolder {
    membership: Membership,
    extent: SetExtent,
}

#[derive(Debug, PartialEq, Serialize, Deserialize, WireModel, WireSource)]
#[wire(view = ReferenceHolderView)]
#[wire_source(error = ReferenceHolderError, constructed, buffered_error = ReferenceHolderBufferedError)]
struct ReferenceHolder {
    assertion: ReferenceAssertion,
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
fn every_membership_and_extent_projects_the_record_it_names() {
    for membership in [Membership::Included, Membership::Excluded] {
        for extent in [SetExtent::Open, SetExtent::Closed] {
            let value = MembershipHolder { membership, extent };
            let text = serde_json::to_string(&value).unwrap();
            assert_eq!(
                projected_record::<MembershipHolder>(text.as_bytes()),
                Ok(encode_record(&value).unwrap()),
                "{text}"
            );
        }
    }
}

#[test]
fn a_reference_assertion_projects_the_record_it_names() {
    let reference = CrossReference::builder()
        .target(StageAddress::RuntimeImage(VirtualAddress::new(64)))
        .kind(CrossReferenceKind::Jump)
        .build();
    let value = ReferenceHolder {
        assertion: ReferenceAssertion::builder()
            .reference(reference)
            .membership(Membership::Excluded)
            .build(),
    };
    let text = serde_json::to_string(&value).unwrap();
    assert_eq!(
        projected_record::<ReferenceHolder>(text.as_bytes()),
        Ok(encode_record(&value).unwrap())
    );
}

#[derive(Debug, PartialEq, Serialize, Deserialize, WireModel, WireSource)]
#[wire(view = TypedAssertionView)]
#[wire_source(error = TypedAssertionError, constructed, buffered_error = TypedAssertionBufferedError)]
struct TypedAssertion {
    assertion: precision_claims::DataTypeAssertion,
    prototype: precision_claims::PrototypeAssertion,
    encoding: precision_claims::SwitchEntryEncoding,
}

#[test]
fn tagged_assertions_project_the_record_of_the_assertions_they_name() {
    let type_id = "01".repeat(32);
    let text = format!(
        r#"{{"assertion":{{"component":"type","type_id":"{type_id}"}},"prototype":{{"component":"type","type_id":"{type_id}"}},"encoding":{{"kind":"absolute"}}}}"#
    );
    let value: TypedAssertion = serde_json::from_str(&text).unwrap();
    assert_eq!(
        projected_record::<TypedAssertion>(text.as_bytes()),
        Ok(encode_record(&value).unwrap()),
        "{text}"
    );
    let relative = format!(
        r#"{{"assertion":{{"component":"type","type_id":"{type_id}"}},"prototype":{{"component":"type","type_id":"{type_id}"}},"encoding":{{"kind":"relative","base":{{"stage":"runtime_image","address":"4096"}}}}}}"#
    );
    let value: TypedAssertion = serde_json::from_str(&relative).unwrap();
    assert_eq!(
        projected_record::<TypedAssertion>(relative.as_bytes()),
        Ok(encode_record(&value).unwrap()),
        "{relative}"
    );
}
