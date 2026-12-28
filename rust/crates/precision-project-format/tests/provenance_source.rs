//! Provenance values stream to the records of their owned values, and an unknown name is refused.
#![forbid(unsafe_code)]
#![expect(
    clippy::unwrap_used,
    reason = "the fixture values are valid by construction"
)]

use std::convert::Infallible;
use std::ops::ControlFlow;

use precision_binary_model::{ImageStage, InputIdentity};
use precision_claims::{EvidenceClass, ImageAnchor, SourceClass};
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

#[test]
fn an_evidence_class_streams_to_the_record_of_its_owned_value() {
    let owned: EvidenceClass = serde_json::from_str("\"reanchored\"").unwrap();
    assert_eq!(
        projected_record::<EvidenceClass>(b"\"reanchored\""),
        Ok(encode_record(&owned).unwrap())
    );
}

#[test]
fn an_unknown_evidence_class_is_refused() {
    assert!(projected_record::<EvidenceClass>(b"\"forged\"").is_err());
}

#[test]
fn a_source_class_streams_to_the_record_of_its_owned_value() {
    let owned: SourceClass = serde_json::from_str("\"human_decision\"").unwrap();
    assert_eq!(
        projected_record::<SourceClass>(b"\"human_decision\""),
        Ok(encode_record(&owned).unwrap())
    );
}

#[test]
fn an_image_anchor_streams_to_the_record_of_its_owned_value() {
    let owned = ImageAnchor::builder()
        .input(InputIdentity::of_content(b"image"))
        .stage(ImageStage::FileImage)
        .build();
    let text = serde_json::to_string(&owned).unwrap();
    assert_eq!(
        projected_record::<ImageAnchor>(text.as_bytes()),
        Ok(encode_record(&owned).unwrap())
    );
}
