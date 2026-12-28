//! Deeply nested unknown members of the stored roots: every object root here denies unknown fields, so serde
//! refuses the member, and the source refuses it with the same typed cause and no stack failure.

#![forbid(unsafe_code)]
#![expect(
    clippy::unwrap_used,
    reason = "the fixture values are valid by construction"
)]

use std::convert::Infallible;
use std::ops::ControlFlow;

use precision_attribution::{AttributionRecord, AuthorName, ClientName, TrackingLevel};
use precision_binary_model::{InputIdentity, VirtualAddress};
use precision_claims::{
    AnalysisRequest, NamespaceId, Producer, ProducerName, ProducerVersion, SelectedAnalysis,
    SelectedAnalysisSet,
};
use precision_project_format::SourceDocument;
use precision_resource_bounds::ResourceBounds;
use precision_resource_bounds::ScopedMemory;
use precision_wire_model::{Projection, SourceModel};

/// Nesting of the unknown value: below serde's recursion limit, so serde refuses the same text by the member.
const UNKNOWN_DEPTH: usize = 100;

fn selection() -> SelectedAnalysis {
    SelectedAnalysis::builder()
        .namespace(NamespaceId::new(InputIdentity::of_content(b"recipe")))
        .request(
            AnalysisRequest::builder()
                .input(InputIdentity::of_content(b"original binary"))
                .producer(
                    Producer::builder()
                        .name(ProducerName::new("deep-unknown-fixture").unwrap())
                        .version(ProducerVersion::new("1.0.0").unwrap())
                        .build(),
                )
                .additional_entries(vec![VirtualAddress::new(16)])
                .minimum_string_characters(4)
                .build(),
        )
        .selected_by(
            TrackingLevel::Complete.project(
                &AttributionRecord::builder()
                    .client(ClientName::new("fixture-client").unwrap())
                    .author(AuthorName::new("author").unwrap())
                    .build(),
            ),
        )
        .build()
}

/// An array nested `depth` levels around a single number.
fn nested(depth: usize) -> serde_json::Value {
    (0..depth).fold(serde_json::json!(0), |inner, _| {
        serde_json::Value::Array(vec![inner])
    })
}

fn projected<Declared: SourceModel>(text: &[u8]) -> Result<Projection, String> {
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let document = SourceDocument::parse(text, &memory).map_err(|error| format!("{error:?}"))?;
    document
        .with_model::<Declared, Infallible>(&mut |_| Ok(ControlFlow::Continue(())))
        .map_err(|error| format!("{error:?}"))
}

#[test]
fn a_deeply_nested_unknown_member_is_refused_as_serde_refuses_it() {
    let set = SelectedAnalysisSet::new(vec![selection()]).unwrap();
    let mut value = serde_json::to_value(&set).unwrap();
    let first = value
        .as_array_mut()
        .and_then(|elements| elements.first_mut())
        .and_then(serde_json::Value::as_object_mut)
        .unwrap();
    first.insert("unknown".to_owned(), nested(UNKNOWN_DEPTH));
    let text = serde_json::to_vec(&value).unwrap();
    assert!(
        serde_json::from_slice::<SelectedAnalysisSet>(&text).is_err(),
        "serde refuses the unknown member"
    );
    let refusal = projected::<SelectedAnalysisSet>(&text).unwrap_err();
    assert!(
        refusal.contains("Unknown") || refusal.contains("unknown"),
        "the source refuses the unknown member, got {refusal}"
    );
}
