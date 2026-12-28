//! The namespace evidence is constructed from its source: the serde text of a value projects the record of that
//! value, through the read certificate, the qualification and its typed refusals.

#![forbid(unsafe_code)]
#![expect(
    clippy::unwrap_used,
    reason = "the fixture values are valid by construction"
)]

use std::convert::Infallible;
use std::ops::ControlFlow;

use precision_binary_model::{DecodeError, InputIdentity, StageMappingError, VirtualAddress};
use precision_claims::{
    NamespaceEvidence, NamespaceId, NativeQualification, NativeQualificationRefusal,
    ReadCertificate, ReadObservation, ReadSelector,
};
use precision_project_format::{
    ByteSink, EmissionMode, SourceDocument, emit_scoped, encode_record,
};
use precision_resource_bounds::ResourceBounds;
use precision_resource_bounds::ScopedMemory;
use precision_wire_model::{Projection, SourceModel};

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

/// Asserts that the serde text of `owned` projects the record of `owned`.
fn assert_serde_text_constructs_the_owned_record(owned: &NamespaceEvidence) {
    let text = serde_json::to_string(owned).unwrap();
    let expected = encode_record(owned).unwrap();
    assert_eq!(
        projected_record::<NamespaceEvidence>(text.as_bytes()),
        Ok(expected),
        "the source of {text} projects the record of the owned value"
    );
}

fn evidence_with(refusals: Vec<NativeQualificationRefusal>) -> NamespaceEvidence {
    let input = InputIdentity::of_content(b"input");
    NamespaceEvidence {
        namespace: NamespaceId::new(input),
        reads: ReadCertificate::new(vec![
            ReadObservation::builder()
                .selector(ReadSelector::Policy)
                .witness(input)
                .build(),
        ]),
        qualification: NativeQualification {
            references: Vec::new(),
            return_reads: vec![VirtualAddress::new(1), VirtualAddress::new(u64::MAX)],
            return_queries: Vec::new(),
            mapping: input,
            refusals,
        },
    }
}

#[test]
fn a_qualification_with_an_unproven_root_constructs_its_record() {
    assert_serde_text_constructs_the_owned_record(&evidence_with(vec![
        NativeQualificationRefusal::UnprovenRoot {
            address: VirtualAddress::new(2),
        },
    ]));
}

#[test]
fn a_decode_refusal_constructs_through_its_decode_error() {
    assert_serde_text_constructs_the_owned_record(&evidence_with(vec![
        NativeQualificationRefusal::Decode {
            address: VirtualAddress::new(3),
            source: DecodeError::Truncated,
        },
    ]));
}

#[test]
fn a_mapping_refusal_constructs_through_its_stage_mapping_error() {
    assert_serde_text_constructs_the_owned_record(&evidence_with(vec![
        NativeQualificationRefusal::Mapping {
            address: VirtualAddress::new(4),
            source: StageMappingError::EmptySegment,
        },
    ]));
}

#[test]
fn an_unknown_member_of_the_evidence_is_refused() {
    let valid = serde_json::to_string(&evidence_with(Vec::new())).unwrap();
    let with_extra = valid.strip_suffix('}').unwrap().to_owned() + r#","extra":1}"#;
    let refusal = projected_record::<NamespaceEvidence>(with_extra.as_bytes()).unwrap_err();
    assert!(
        refusal.contains("Unknown"),
        "an unknown member of the evidence is refused, got {refusal}"
    );
}
