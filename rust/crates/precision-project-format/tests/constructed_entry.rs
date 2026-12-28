//! Constructed examined-namespace entries: the inline form and the reference form each project their record.

#![forbid(unsafe_code)]
#![expect(
    clippy::unwrap_used,
    reason = "the fixture values are valid by construction"
)]

use std::convert::Infallible;
use std::ops::ControlFlow;

use precision_binary_model::InputIdentity;
use precision_claims::{
    EvidenceAddress, EvidenceDigest, ExaminedNamespace, ExaminedNamespaceEntry,
    ExaminedNamespaceReference, NamespaceId, ReadCertificate, RealisationDigest,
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
#[wire(view = AnalysedView)]
#[wire_source(error = AnalysedError, constructed, buffered_error = AnalysedBufferedError)]
struct Analysed {
    entry: ExaminedNamespaceEntry,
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
        canonical: Sequence::new(3),
        incarnation: InputIdentity::of_content(b"store"),
        derived: Sequence::new(4),
        view: InputIdentity::of_content(b"view"),
    }
}

fn inline_entry() -> ExaminedNamespaceEntry {
    ExaminedNamespaceEntry::Inline(
        ExaminedNamespace::builder()
            .namespace(NamespaceId::new(InputIdentity::of_content(b"recipe")))
            .read_revision(revision())
            .reads(ReadCertificate::new(Vec::new()))
            .references(Vec::new())
            .build(),
    )
}

fn referenced_entry() -> ExaminedNamespaceEntry {
    ExaminedNamespaceEntry::Referenced(
        ExaminedNamespaceReference::builder()
            .namespace(NamespaceId::new(InputIdentity::of_content(b"recipe")))
            .digest(EvidenceDigest::new(InputIdentity::of_content(b"digest")))
            .realisation(RealisationDigest::new(InputIdentity::of_content(
                b"realisation",
            )))
            .read_revision(revision())
            .address(EvidenceAddress::new(InputIdentity::of_content(b"address")))
            .build(),
    )
}

#[test]
fn an_inline_entry_projects_the_record_of_the_entry_it_built() {
    let value = Analysed {
        entry: inline_entry(),
    };
    let text = serde_json::to_string(&value).unwrap();
    assert_eq!(
        projected_record::<Analysed>(text.as_bytes()),
        Ok(encode_record(&value).unwrap())
    );
}

#[test]
fn a_referenced_entry_projects_the_record_of_the_entry_it_built() {
    let value = Analysed {
        entry: referenced_entry(),
    };
    let text = serde_json::to_string(&value).unwrap();
    assert_eq!(
        projected_record::<Analysed>(text.as_bytes()),
        Ok(encode_record(&value).unwrap())
    );
}

#[test]
fn an_entry_matching_neither_form_is_refused() {
    let refusal = projected_record::<Analysed>(br#"{"entry":{}}"#).unwrap_err();
    assert!(
        refusal.contains("Neither"),
        "an entry matching neither form is refused, got {refusal}"
    );
}
