//! Constructed examined namespaces: the revision, the native references and the namespace project their records.

#![forbid(unsafe_code)]
#![expect(
    clippy::unwrap_used,
    reason = "the fixture values are valid by construction"
)]

use std::convert::Infallible;
use std::ops::ControlFlow;

use precision_binary_model::{FileOffset, InputIdentity, StageAddress, VirtualAddress};
use precision_claims::{
    CrossReferenceKind, ExaminedNamespace, NamespaceId, NativeReference, ReadCertificate,
};
use precision_journal_model::{AnalysisRevision, Sequence};
use precision_project_format::{
    ByteSink, EmissionMode, SourceDocument, emit_scoped, encode_record,
};
use precision_resource_bounds::ResourceBounds;
use precision_resource_bounds::ScopedMemory;
use precision_wire_model::{Projection, SourceModel};
use precision_wire_model_derive::{WireModel, WireSource};
use serde::{Deserialize, Serialize};

#[derive(Debug, PartialEq, Serialize, Deserialize, WireModel, WireSource)]
#[wire(view = RevisedView)]
#[wire_source(error = RevisedError, constructed, buffered_error = RevisedBufferedError)]
struct Revised {
    revision: AnalysisRevision,
}

#[derive(Debug, PartialEq, Serialize, Deserialize, WireModel, WireSource)]
#[wire(view = ExaminedHolderView)]
#[wire_source(error = ExaminedHolderError, constructed, buffered_error = ExaminedHolderBufferedError)]
struct ExaminedHolder {
    examined: ExaminedNamespace,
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

fn revision() -> AnalysisRevision {
    AnalysisRevision {
        canonical: Sequence::new(7),
        incarnation: InputIdentity::of_content(b"store"),
        derived: Sequence::new(9),
        view: InputIdentity::of_content(b"view"),
    }
}

fn reference() -> NativeReference {
    NativeReference::builder()
        .input(InputIdentity::of_content(b"image"))
        .instruction(VirtualAddress::new(4096))
        .source(StageAddress::FileImage(FileOffset::new(16)))
        .target(StageAddress::RuntimeImage(VirtualAddress::new(512)))
        .kind(CrossReferenceKind::Call)
        .bytes(vec![0xe8, 0x00, 0x01])
        .build()
}

#[test]
fn a_constructed_revision_projects_the_record_of_the_revision_it_built() {
    let value = Revised {
        revision: revision(),
    };
    let text = serde_json::to_string(&value).unwrap();
    assert_eq!(
        projected_record::<Revised>(text.as_bytes()),
        Ok(encode_record(&value).unwrap())
    );
}

#[test]
fn a_constructed_examined_namespace_projects_through_its_buffered_construction() {
    let value = ExaminedHolder {
        examined: ExaminedNamespace::builder()
            .namespace(NamespaceId::new(InputIdentity::of_content(b"recipe")))
            .read_revision(revision())
            .reads(ReadCertificate::new(Vec::new()))
            .references(vec![reference()])
            .build(),
    };
    let text = serde_json::to_string(&value).unwrap();
    assert_eq!(
        projected_record::<ExaminedHolder>(text.as_bytes()),
        Ok(encode_record(&value).unwrap())
    );
}
