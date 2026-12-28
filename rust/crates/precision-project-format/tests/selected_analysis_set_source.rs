//! Selected-analysis set source validation: canonical order, per-element refusal and exact emission parity.

#![cfg(test)]
#![forbid(unsafe_code)]

use std::convert::Infallible;
use std::ops::ControlFlow;

use precision_attribution::{AttributionRecord, AuthorName, ClientName, TrackingLevel};
use precision_binary_model::{InputIdentity, VirtualAddress};
use precision_claims::{
    AnalysisRequest, NamespaceId, Producer, ProducerName, ProducerVersion, SelectedAnalysis,
    SelectedAnalysisError, SelectedAnalysisSet,
};
use precision_project_format::{
    ByteSink, EmissionMode, ModelSourceError, SourceDocument, emit_scoped, encode_record,
};
use precision_resource_bounds::ResourceBounds;
use precision_resource_bounds::ScopedMemory;
use precision_wire_model::Projection;

fn selection(recipe: &[u8], author: &str) -> SelectedAnalysis {
    SelectedAnalysis::builder()
        .namespace(NamespaceId::new(InputIdentity::of_content(recipe)))
        .request(
            AnalysisRequest::builder()
                .input(InputIdentity::of_content(b"original binary"))
                .producer(
                    Producer::builder()
                        .name(ProducerName::new("set-source-fixture").unwrap())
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
                    .author(AuthorName::new(author).unwrap())
                    .build(),
            ),
        )
        .build()
}

/// Canonical record text of a set, one element per namespace, in namespace order.
fn canonical_text(set: &SelectedAnalysisSet) -> Vec<u8> {
    encode_record(set).unwrap()
}

/// Parses `text` as a selected-analysis set and projects the validated model.
fn with_source(text: &[u8]) -> Result<Projection, String> {
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let document = SourceDocument::parse(text, &memory).map_err(|error| format!("{error:?}"))?;
    let outcome = document.with_model::<SelectedAnalysisSet, Infallible>(&mut |value| {
        let mut output = ByteSink::default();
        emit_scoped(value, EmissionMode::Record, &mut output).unwrap();
        Ok(ControlFlow::Continue(()))
    });
    assert_eq!(memory.retained_bytes(), 0);
    outcome.map_err(|error| format!("{error:?}"))
}

#[test]
fn canonical_set_source_projects_the_same_record_as_the_owned_set() {
    let set = SelectedAnalysisSet::new(vec![
        selection(b"first recipe", "first user"),
        selection(b"second recipe", "second user"),
    ])
    .unwrap();
    let text = canonical_text(&set);
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let document = SourceDocument::parse(&text, &memory).unwrap();
    let mut emitted = Vec::new();
    let outcome = document.with_model::<SelectedAnalysisSet, Infallible>(&mut |value| {
        let mut output = ByteSink::default();
        emit_scoped(value, EmissionMode::Record, &mut output).unwrap();
        emitted = output.into_bytes();
        Ok(ControlFlow::Continue(()))
    });
    assert_eq!(outcome.unwrap(), Projection::Completed);
    assert_eq!(emitted, text);
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn an_empty_set_source_is_the_empty_canonical_set() {
    let set = SelectedAnalysisSet::default();
    assert_eq!(
        with_source(&canonical_text(&set)).unwrap(),
        Projection::Completed
    );
}

#[test]
fn a_reversed_order_source_is_refused_as_noncanonical() {
    let first = selection(b"first recipe", "first user");
    let second = selection(b"second recipe", "second user");
    let (low, high) = if first.namespace <= second.namespace {
        (first, second)
    } else {
        (second, first)
    };
    let reversed = serde_json::to_vec(&vec![high, low]).unwrap();
    let error = with_source(&reversed).unwrap_err();
    let message = format!("{error:?}");
    assert!(
        message.contains("NotCanonical"),
        "a reversed set is a canonical refusal, got {message}"
    );
}

#[test]
fn owned_conflicts_and_borrowed_duplicate_order_keep_their_own_causes() {
    let first = selection(b"same recipe", "first user");
    let conflict = selection(b"same recipe", "second user");
    let other = selection(b"other recipe", "other user");
    let namespace = first.namespace;
    for entries in [
        vec![first.clone(), conflict.clone()],
        vec![first.clone(), other, conflict],
    ] {
        assert!(matches!(SelectedAnalysisSet::new(entries.clone()),
            Err(SelectedAnalysisError::ConflictingNamespace { namespace: actual }) if actual == namespace));
        let text = serde_json::to_vec(&entries).unwrap();
        assert_source_order_refusal(&text);
    }

    let entries = vec![first.clone(), first];
    assert_eq!(
        SelectedAnalysisSet::new(entries.clone())
            .unwrap()
            .selections()
            .len(),
        1
    );
    let text = serde_json::to_vec(&entries).unwrap();
    assert_source_order_refusal(&text);
}

fn assert_source_order_refusal(text: &[u8]) {
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let document = SourceDocument::parse(text, &memory).unwrap();
    let refusal = document.with_model::<SelectedAnalysisSet, Infallible>(&mut |_| {
        panic!("duplicate selection reached visitor")
    });
    let Err(ModelSourceError::Domain { source }) = refusal else {
        panic!("duplicate selections must fail the canonical gate: {refusal:?}");
    };
    let mut cause: Option<&(dyn std::error::Error + 'static)> = Some(&source);
    let mut found = false;
    while let Some(error) = cause {
        found |= matches!(
            error.downcast_ref::<precision_wire_model::CanonicalSequenceError>(),
            Some(precision_wire_model::CanonicalSequenceError::NotCanonical { .. })
        );
        cause = error.source();
    }
    assert!(
        found,
        "the canonical order cause must be retained: {source:?}"
    );
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn a_malformed_element_after_an_order_violation_is_reported_as_malformed() {
    let first = selection(b"first recipe", "first user");
    let second = selection(b"second recipe", "second user");
    let (low, high) = if first.namespace <= second.namespace {
        (first, second)
    } else {
        (second, first)
    };
    // The order violation is only reported once every element has validated.
    let elements = vec![
        serde_json::to_value(&high).unwrap(),
        serde_json::to_value(&low).unwrap(),
        serde_json::json!({}),
    ];
    let text = serde_json::to_vec(&elements).unwrap();
    let error = with_source(&text).unwrap_err();
    let message = format!("{error:?}");
    assert!(
        message.contains("Element("),
        "a malformed element is reported as malformed, got {message}"
    );
    assert!(
        !message.contains("NotCanonical"),
        "the order is not reported ahead of the malformed element, got {message}"
    );
}

#[test]
fn a_duplicate_namespace_source_is_refused_as_noncanonical() {
    let first = selection(b"first recipe", "first user");
    let duplicate = serde_json::to_vec(&vec![first.clone(), first]).unwrap();
    let error = with_source(&duplicate).unwrap_err();
    assert!(format!("{error:?}").contains("NotCanonical"));
}

#[test]
fn a_non_sequence_source_is_a_shape_refusal() {
    let error = with_source(b"{}").unwrap_err();
    assert!(format!("{error:?}").contains("Shape"), "got {error:?}");
}
