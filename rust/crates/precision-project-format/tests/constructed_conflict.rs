//! Constructed conflict members: each form of the disputed member projects the record of the member it names.

#![forbid(unsafe_code)]
#![expect(
    clippy::unwrap_used,
    reason = "the fixture values are valid by construction"
)]

use std::convert::Infallible;
use std::ops::ControlFlow;

use precision_binary_model::{FileOffset, StageAddress, VirtualAddress};
use precision_claims::{ConflictMember, CrossReference, CrossReferenceKind};
use precision_project_format::{
    ByteSink, EmissionMode, SourceDocument, emit_scoped, encode_record,
};
use precision_resource_bounds::ResourceBounds;
use precision_resource_bounds::ScopedMemory;
use precision_wire_model::{Projection, SourceModel};
use precision_wire_model_derive::{WireModel, WireSource};
use serde::{Deserialize, Serialize};

#[derive(Debug, PartialEq, Serialize, Deserialize, WireModel, WireSource)]
#[wire(view = ConflictingView)]
#[wire_source(error = ConflictingError, constructed, buffered_error = ConflictingBufferedError)]
struct Conflicting {
    member: ConflictMember,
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

/// Asserts that the canonical wire form of `member` projects the record of the member it names.
fn assert_member_record(member: ConflictMember) {
    let value = Conflicting { member };
    let text = serde_json::to_string(&value).unwrap();
    assert_eq!(
        projected_record::<Conflicting>(text.as_bytes()),
        Ok(encode_record(&value).unwrap()),
        "{text}"
    );
}

#[test]
fn every_conflict_member_form_projects_the_record_of_the_member_it_names() {
    assert_member_record(ConflictMember::CallTarget {
        target: StageAddress::RuntimeImage(VirtualAddress::new(4096)),
    });
    assert_member_record(ConflictMember::SwitchTarget {
        target: StageAddress::FileImage(FileOffset::new(8)),
    });
    assert_member_record(ConflictMember::CrossReference {
        reference: CrossReference::builder()
            .target(StageAddress::RuntimeImage(VirtualAddress::new(16)))
            .kind(CrossReferenceKind::Data)
            .build(),
    });
}

#[test]
fn an_undeclared_conflict_member_kind_is_refused() {
    let refusal = projected_record::<Conflicting>(br#"{"member":{"kind":"unknown"}}"#).unwrap_err();
    assert!(
        refusal.contains("Unknown"),
        "an undeclared member kind is refused, got {refusal}"
    );
}
