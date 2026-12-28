//! The claim content from serde text: canonical dependency lists project serde's record, and a repeated
//! dependency is refused as not canonical, the ruling of the dependency order.
#![forbid(unsafe_code)]
#![expect(
    clippy::unwrap_used,
    reason = "the fixture values are valid by construction"
)]

use std::convert::Infallible;
use std::ops::ControlFlow;

use precision_attribution::{AttributionRecord, AuthorName, ClientName, TrackingLevel};
use precision_binary_model::{InputIdentity, StageAddress, VirtualAddress};
use precision_claims::{
    ClaimContent, Element, EvidenceClass, FactKey, FactKind, FactValue, NameRole, Producer,
    ProducerName, ProducerVersion, SourceClass, SymbolName,
};
use precision_project_format::{
    ByteSink, EmissionMode, SourceDocument, emit_scoped, encode_record,
};
use precision_resource_bounds::ResourceBounds;
use precision_resource_bounds::ScopedMemory;
use precision_wire_model::{Projection, SourceModel};

fn element(address: u64) -> Element {
    Element::new(
        InputIdentity::of_content(b"image"),
        StageAddress::RuntimeImage(VirtualAddress::new(address)),
    )
}

fn key(address: u64) -> FactKey {
    FactKey::builder()
        .element(element(address))
        .kind(FactKind::Name)
        .build()
}

fn owned(dependencies: Vec<FactKey>) -> ClaimContent {
    let record = AttributionRecord::builder()
        .client(ClientName::new("cli").unwrap())
        .author(AuthorName::new("author").unwrap())
        .build();
    ClaimContent::builder()
        .bounds(&ResourceBounds::default())
        .element(element(0x1000))
        .value(FactValue::Name {
            name: SymbolName::new("main").unwrap(),
            role: NameRole::Primary,
        })
        .source(SourceClass::DebugInformation)
        .producer(
            Producer::builder()
                .name(ProducerName::new("pdb-import").unwrap())
                .version(ProducerVersion::new("1.0.0").unwrap())
                .build(),
        )
        .attribution(TrackingLevel::Complete.project(&record))
        .evidence(EvidenceClass::Exact)
        .dependencies(dependencies)
        .build()
        .unwrap()
}

/// The serialized claim with its dependency array replaced by `dependencies`.
fn text_with(dependencies: &[FactKey]) -> Vec<u8> {
    let mut value = serde_json::to_value(owned(Vec::new())).unwrap();
    value.as_object_mut().unwrap().insert(
        "dependencies".to_owned(),
        serde_json::to_value(dependencies).unwrap(),
    );
    serde_json::to_vec(&value).unwrap()
}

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
fn canonical_dependency_lists_project_the_record_serde_decodes() {
    for dependencies in [
        Vec::new(),
        vec![key(0x1000)],
        vec![key(0x1000), key(0x2000), key(0x3000)],
    ] {
        let owned = owned(dependencies);
        let text = serde_json::to_vec(&owned).unwrap();
        let decoded: ClaimContent = serde_json::from_slice(&text).unwrap();
        assert_eq!(decoded, owned, "serde decodes the same content");
        assert_eq!(
            projected_record::<ClaimContent>(&text),
            Ok(encode_record(&owned).unwrap())
        );
    }
}

#[test]
fn a_repeated_dependency_is_refused_as_not_canonical_although_serde_deduplicates_it() {
    let repeated = text_with(&[key(0x1000), key(0x1000)]);
    let decoded: ClaimContent = serde_json::from_slice(&repeated).unwrap();
    assert_eq!(decoded.dependencies().len(), 1);
    let refusal = projected_record::<ClaimContent>(&repeated).unwrap_err();
    assert!(
        refusal.contains("NotCanonical"),
        "the stored canonical form refuses a repeated dependency, got {refusal}"
    );
}
