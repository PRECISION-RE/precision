//! Borrowed stored Claim validation with the complete typed identifier.
#![cfg(test)]
#![forbid(unsafe_code)]

use std::collections::BTreeSet;

use precision_attribution::{AttributionRecord, AuthorName, ClientName, TrackingLevel};
use precision_binary_model::{InputIdentity, StageAddress, VirtualAddress};
use precision_claims::{
    Claim, ClaimContent, ClaimError, Element, EvidenceClass, FactKind, FactValue, NameRole,
    Producer, ProducerName, ProducerVersion, SourceClass, SymbolName,
};
use precision_project_format::{
    EmissionMode, Expectation, SourceError, SourceKind, StoredRootError, encode_record,
    validate_stored_root,
};
use precision_resource_bounds::ResourceBounds;
use precision_resource_bounds::ScopedMemory;
use precision_wire_model::{Buffered, SourceShape, SourceShapeError};

#[path = "support/source_workspace.rs"]
mod bounded_source;
#[path = "../../precision-claims/tests/claim_fixtures/mod.rs"]
mod claim_fixtures;
#[path = "support/content_fields.rs"]
mod content_fields;
#[path = "../../precision-claims/tests/fact_fixtures/data_type_assertions.rs"]
mod data_type_assertions;
#[path = "../../precision-claims/tests/fact_fixtures/mod.rs"]
mod fact_fixtures;
#[path = "support/source_delivery.rs"]
mod source_delivery;
#[path = "support/source_domain.rs"]
mod source_domain;
#[path = "support/source_parity.rs"]
mod source_parity;
#[path = "support/source_reference.rs"]
mod source_reference;

fn claim(address: u64) -> Claim {
    claim_with_value(
        address,
        FactValue::Name {
            name: SymbolName::new("main").unwrap(),
            role: NameRole::Primary,
        },
    )
}

fn claim_with_value(address: u64, value: FactValue) -> Claim {
    let element = Element::new(
        InputIdentity::of_content(b"image"),
        StageAddress::RuntimeImage(VirtualAddress::new(address)),
    );
    claim_for_element(element, value)
}

fn claim_for_element(element: Element, value: FactValue) -> Claim {
    let record = AttributionRecord::builder()
        .client(ClientName::new("cli").unwrap())
        .author(AuthorName::new("author").unwrap())
        .build();
    let content = ClaimContent::builder()
        .bounds(&ResourceBounds::default())
        .element(element)
        .value(value)
        .source(SourceClass::DebugInformation)
        .producer(
            Producer::builder()
                .name(ProducerName::new("pdb-import").unwrap())
                .version(ProducerVersion::new("1.0.0").unwrap())
                .build(),
        )
        .attribution(TrackingLevel::Complete.project(&record))
        .evidence(EvidenceClass::Exact)
        .build()
        .unwrap();
    Claim::new(content)
}

fn assert_claim_parity(bytes: &[u8]) {
    let modes = [EmissionMode::Record, EmissionMode::Identity];
    source_parity::parity::<Claim>(bytes, &modes);
    source_parity::parity_as::<Buffered<Claim>, Claim>(bytes, &modes);
    source_parity::parity_as::<source_reference::Reference<Claim>, Claim>(bytes, &modes);
}

#[test]
fn semantic_type_elements_preserve_the_successful_second_untagged_candidate() {
    use precision_claims::DataTypeAssertion;
    use precision_types::TypeId;

    let type_id = TypeId::from_digest([7; 32]);
    let owned = claim_for_element(
        Element::Type { type_id },
        FactValue::DataType {
            assertion: DataTypeAssertion::Type { type_id },
        },
    );
    assert_claim_parity(&encode_record(&owned).unwrap());
}

#[test]
fn a_long_failed_untagged_element_preserves_both_original_candidate_causes() {
    let mut stored = serde_json::to_value(claim(0x1000)).unwrap();
    stored["content"]["element"] = serde_json::json!([vec![0; 8193]]);
    let bytes = serde_json::to_vec(&stored).unwrap();
    assert!(bytes.len() > 4096);
    assert_eq!(
        serde_json::from_slice::<Claim>(&bytes)
            .unwrap_err()
            .classify(),
        serde_json::error::Category::Data
    );
    assert_failed_claim_element::<Claim>(&bytes);
    assert_failed_claim_element::<Buffered<Claim>>(&bytes);
    assert_failed_claim_element::<source_reference::Reference<Claim>>(&bytes);
}

fn assert_failed_claim_element<Root: precision_wire_model::SourceModel>(bytes: &[u8]) {
    type ElementSourceFailure = <Element as precision_wire_model::SourceModel>::Error;
    let bounds = ResourceBounds::builder().pass_memory_bytes(16384).build();
    let measured = allocation_counter::measure(|| {
        let leases = source_domain::assert_domain_with_resources::<Root, ElementSourceFailure>(
            bytes,
            &bounds,
            |cause| {
                let ElementSourceFailure::Neither {
                    address,
                    element_type,
                    ..
                } = cause
                else {
                    panic!("expected both element alternatives to fail: {cause:?}")
                };
                source_domain::inspect_cause::<SourceShapeError>(address, |cause| {
                    assert_eq!(
                        cause,
                        &SourceShapeError::Mismatch {
                            expected: SourceShape::Text,
                            found: SourceShape::Sequence
                        }
                    );
                });
                source_domain::inspect_cause::<SourceShapeError>(element_type, |cause| {
                    assert_eq!(
                        cause,
                        &SourceShapeError::Mismatch {
                            expected: SourceShape::Object,
                            found: SourceShape::Sequence
                        }
                    );
                });
            },
        );
        assert!(
            leases >= 2,
            "both original alternatives retain diagnostic custody"
        );
    });
    assert!(measured.bytes_max <= 4096 - 32, "{measured:?}");
    eprintln!(
        "claim_failed_element_source_bytes={} heap_peak_bytes={}",
        bytes.len(),
        measured.bytes_max
    );
}

#[test]
fn duplicate_and_unknown_stored_claim_fields_keep_the_original_wire_refusal() {
    let owned = claim(0x1000);
    let json = serde_json::to_string(&owned).unwrap();
    let duplicate = format!(
        "{{\"id\":{},{}",
        serde_json::to_string(&owned.id()).unwrap(),
        &json[1..]
    );
    let unknown = format!("{{\"extra\":null,{}", &json[1..]);
    let mut nested = serde_json::to_value(&owned).unwrap();
    nested["content"]["extra"] = serde_json::json!(null);
    for bytes in [
        duplicate.into_bytes(),
        unknown.into_bytes(),
        serde_json::to_vec(&nested).unwrap(),
    ] {
        assert_eq!(
            serde_json::from_slice::<Claim>(&bytes)
                .unwrap_err()
                .classify(),
            serde_json::error::Category::Data
        );
        assert_claim_wire_refusal::<Claim>(&bytes);
        assert_claim_wire_refusal::<Buffered<Claim>>(&bytes);
        assert_claim_wire_refusal::<source_reference::Reference<Claim>>(&bytes);
    }
}

fn assert_claim_wire_refusal<Root: precision_wire_model::SourceModel>(bytes: &[u8]) {
    type ClaimSourceFailure = <Claim as precision_wire_model::SourceModel>::Error;
    source_domain::assert_domain_with::<Root, ClaimSourceFailure>(bytes, |cause| {
        assert!(matches!(cause, ClaimSourceFailure::Wire(_)), "{cause:?}");
    });
}

#[test]
fn deep_unknown_and_duplicate_claim_values_are_validated_before_wire_refusal() {
    type ClaimSourceFailure = <Claim as precision_wire_model::SourceModel>::Error;
    let json = serde_json::to_string(&claim(0x1000)).unwrap();
    let deep = format!("{}0{}", "[".repeat(10000), "]".repeat(10000));
    let unknown = format!("{{\"extra\":{deep},{}", &json[1..]);
    let duplicate = format!("{},\"id\":{deep}}}", &json[..json.len() - 1]);
    let bounds = ResourceBounds::builder().pass_memory_bytes(32768).build();
    for text in [unknown, duplicate] {
        assert_eq!(
            serde_json::from_slice::<Claim>(text.as_bytes())
                .unwrap_err()
                .classify(),
            serde_json::error::Category::Data
        );
        let measured = allocation_counter::measure(|| {
            source_domain::assert_domain_with_resources::<Claim, ClaimSourceFailure>(
                text.as_bytes(),
                &bounds,
                |cause| {
                    assert!(matches!(cause, ClaimSourceFailure::Wire(_)), "{cause:?}");
                },
            );
        });
        assert!(measured.bytes_max <= 32768 - 32, "{measured:?}");
        eprintln!(
            "claim_discarded_source_bytes={} heap_peak_bytes={}",
            text.len(),
            measured.bytes_max
        );
    }
}

#[test]
fn malformed_deep_unknown_claim_values_are_not_discarded_before_document_validation() {
    let json = serde_json::to_string(&claim(0x1000)).unwrap();
    let prefix = format!("{{\"extra\":{}", "[".repeat(10000));
    let text = format!("{prefix}x{},{}", "]".repeat(10000), &json[1..]);
    let bounds = ResourceBounds::builder().pass_memory_bytes(32768).build();
    let memory = ScopedMemory::new(&bounds);
    let sibling = memory.reserve(32).unwrap();
    for mode in [EmissionMode::Record, EmissionMode::Identity] {
        let error = validate_stored_root::<Claim, _>(text.as_bytes(), mode, &memory).unwrap_err();
        assert!(
            matches!(error, StoredRootError::Source { source: SourceError::Lexical { offset, .. } } if offset == prefix.len()),
            "{error:?}"
        );
        assert_eq!(memory.retained_bytes(), 32);
    }
    drop(sibling);
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn a_malformed_claim_suffix_precedes_an_earlier_canonical_byte_mismatch() {
    let bytes = encode_record(&claim(0x1000)).unwrap();
    assert_malformed_claim_suffix::<Claim>(&bytes);
    assert_malformed_claim_suffix::<Buffered<Claim>>(&bytes);
    assert_malformed_claim_suffix::<source_reference::Reference<Claim>>(&bytes);
}

fn assert_malformed_claim_suffix<Root: precision_wire_model::SourceModel>(canonical: &[u8]) {
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let sibling = memory.reserve(32).unwrap();
    let mut alternate = vec![b' '];
    alternate.extend_from_slice(canonical);
    assert_eq!(alternate.last(), Some(&b'}'));
    let malformed = &alternate[..alternate.len() - 1];
    for mode in [EmissionMode::Record, EmissionMode::Identity] {
        assert!(matches!(
            validate_stored_root::<Root, _>(canonical, mode, &memory),
            Ok(std::ops::ControlFlow::Continue(()))
        ));
        assert!(matches!(
            validate_stored_root::<Root, _>(&alternate, mode, &memory),
            Err(StoredRootError::NotCanonical)
        ));
        let error = validate_stored_root::<Root, _>(malformed, mode, &memory).unwrap_err();
        let StoredRootError::Source {
            source: SourceError::Grammar(cause),
        } = error
        else {
            panic!("incomplete suffix must retain its original grammar cause: {error:?}");
        };
        assert_eq!(cause.offset, malformed.len());
        assert_eq!(cause.expected, Expectation::CommaOrObjectEnd);
        assert_eq!(cause.found, SourceKind::End);
        assert_eq!(memory.retained_bytes(), 32);
    }
    drop(sibling);
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn stored_claim_and_defaulted_content_preserve_named_and_positional_forms() {
    let owned = claim(0x1000);
    let base = serde_json::to_value(&owned).unwrap();
    let mut explicit = base.clone();
    let content = explicit["content"].as_object_mut().unwrap();
    for field in ["anchor", "detail", "decision"] {
        content.insert(field.to_owned(), serde_json::Value::Null);
    }
    content.insert("dependencies".to_owned(), serde_json::json!([]));
    for stored in [&base, &explicit] {
        assert_claim_parity(&serde_json::to_vec(stored).unwrap());
        assert_claim_parity(
            &serde_json::to_vec(&serde_json::json!([
                stored["id"],
                stored["content"],
                stored["status"]
            ]))
            .unwrap(),
        );
    }
    let fields: Vec<_> = content_fields::FIELDS
        .iter()
        .map(|field| explicit["content"][*field].clone())
        .collect();
    for length in 6..=fields.len() {
        let positional = serde_json::json!([explicit["id"], &fields[..length], explicit["status"]]);
        assert_claim_parity(&serde_json::to_vec(&positional).unwrap());
        let mut named = explicit.clone();
        named["content"] = serde_json::to_value(&fields[..length]).unwrap();
        assert_claim_parity(&serde_json::to_vec(&named).unwrap());
    }
}

#[test]
fn a_stored_claim_streams_to_the_record_of_its_owned_claim() {
    let owned = claim(0x1000);
    let text = serde_json::to_string(&owned).unwrap();
    assert_claim_parity(text.as_bytes());
}

#[test]
fn alternate_classification_spellings_keep_the_canonical_refusal() {
    use precision_project_format::open_stored_claim_checked;

    let bytes = String::from_utf8(encode_record(&claim(0x1000)).unwrap()).unwrap();
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let checkpoint = || Ok::<(), std::convert::Infallible>(());
    for (original, alternate) in [
        (r#""evidence":"exact""#, r#""evidence":{"exact":null}"#),
        (
            r#""source":"debug_information""#,
            r#""source":"\u0064ebug_information""#,
        ),
    ] {
        let changed = bytes.replacen(original, alternate, 1);
        assert_ne!(changed, bytes);
        assert!(matches!(
            open_stored_claim_checked(
                changed.as_bytes(),
                EmissionMode::Record,
                &memory,
                &checkpoint
            ),
            Err(StoredRootError::NotCanonical),
        ));
    }
}

#[test]
fn borrowed_claim_identities_match_independent_ascii_anchor_and_unicode_frames() {
    let cases = claim_fixtures::identity::identity_claims();
    assert_eq!(cases.len(), 7);
    for (claim, expected) in cases {
        assert_eq!(claim.id().to_string(), expected);
        assert_claim_parity(&encode_record(&claim).unwrap());
    }
}

#[test]
fn stored_claim_delivery_preserves_stop_original_caller_cause_and_unwind() {
    let bytes = encode_record(&claim(0x1000)).unwrap();
    source_delivery::assert_delivery::<Claim>(&bytes, "claim visitor unwind");
    source_delivery::assert_delivery::<Buffered<Claim>>(&bytes, "claim visitor unwind");
    source_delivery::assert_delivery::<source_reference::Reference<Claim>>(
        &bytes,
        "claim visitor unwind",
    );
}

#[test]
fn a_stored_identifier_the_content_does_not_derive_is_refused() {
    let owned = claim(0x1000);
    let other = claim(0x2000);
    let mut value = serde_json::to_value(&owned).unwrap();
    value["id"] = serde_json::to_value(&other).unwrap()["id"].clone();
    let text = serde_json::to_vec(&value).unwrap();
    let expected = ClaimError::IdMismatch {
        declared: other.id(),
        derived: owned.id(),
    };
    source_domain::assert_domain_cause::<Claim, _>(&text, &expected);
    source_domain::assert_domain_cause::<Buffered<Claim>, _>(&text, &expected);
    source_domain::assert_domain_cause::<source_reference::Reference<Claim>, _>(&text, &expected);
}

#[test]
fn a_late_invalid_status_is_validated_before_the_stored_identifier() {
    let owned = claim(0x1000);
    let other = claim(0x2000);
    let mut stored = serde_json::to_value(&owned).unwrap();
    stored["id"] = serde_json::to_value(&other).unwrap()["id"].clone();
    stored["status"] = serde_json::json!(7);
    let bytes = serde_json::to_vec(&stored).unwrap();
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&bytes).unwrap(),
        stored
    );
    assert_eq!(
        serde_json::from_value::<Claim>(stored)
            .unwrap_err()
            .classify(),
        serde_json::error::Category::Data
    );
    let expected = SourceShapeError::MismatchChoices {
        expected: &[SourceShape::Text, SourceShape::Object],
        found: SourceShape::Number,
    };
    source_domain::assert_domain_cause::<Claim, _>(&bytes, &expected);
    source_domain::assert_domain_cause::<Buffered<Claim>, _>(&bytes, &expected);
    source_domain::assert_domain_cause::<source_reference::Reference<Claim>, _>(&bytes, &expected);
}

#[test]
fn both_status_values_and_external_tag_spellings_keep_the_content_identifier() {
    let owned = claim(0x1000);
    for status in [
        serde_json::json!("active"),
        serde_json::json!({"active": null}),
        serde_json::json!("retracted"),
        serde_json::json!({"retracted": null}),
    ] {
        let mut stored = serde_json::to_value(&owned).unwrap();
        stored["status"] = status;
        let bytes = serde_json::to_vec(&stored).unwrap();
        assert_eq!(
            serde_json::from_slice::<Claim>(&bytes).unwrap().id(),
            owned.id()
        );
        assert_claim_parity(&bytes);
    }
}

#[test]
fn every_stored_claim_value_matches_the_complete_owned_codecs() {
    let values = fact_fixtures::values().unwrap();
    assert_eq!(
        values.iter().map(FactValue::kind).collect::<BTreeSet<_>>(),
        FactKind::ALL.into_iter().collect()
    );
    for value in values {
        let owned = claim_with_value(0, value);
        assert_claim_parity(&serde_json::to_vec(&owned).unwrap());
    }
}

#[test]
fn every_stored_data_type_assertion_preserves_normalized_content_identity() {
    let assertions = data_type_assertions::assertions().unwrap();
    assert_eq!(assertions.len(), 13);
    for assertion in assertions {
        let raw_value = FactValue::DataType { assertion };
        let owned = claim_with_value(0, raw_value.clone());
        let mut stored = serde_json::to_value(&owned).unwrap();
        stored["content"]["value"] = serde_json::to_value(raw_value).unwrap();
        assert_claim_parity(&serde_json::to_vec(&stored).unwrap());
    }
}

#[test]
fn a_complete_stored_claim_projects_large_content_without_owned_metadata() {
    use precision_bounded_text::TextKind;
    use precision_claims::{CommentKind, CommentText};

    let owned = claim_with_value(
        0x1000,
        FactValue::Comment {
            text: CommentText::new("c".repeat(CommentKind::MAX_BYTES)).unwrap(),
        },
    );
    let bytes = encode_record(&owned).unwrap();
    drop(owned);
    assert_bounded_claim(&bytes, &bytes, 16384, "claim");
}

#[test]
fn a_stored_claim_validates_large_escaped_text_without_allocating_decoded_metadata() {
    use precision_bounded_text::TextKind;
    use precision_claims::{CommentKind, CommentText};

    let text = "c".repeat(CommentKind::MAX_BYTES);
    let owned = claim_with_value(
        0x1000,
        FactValue::Comment {
            text: CommentText::new(&text).unwrap(),
        },
    );
    let expected = encode_record(&owned).unwrap();
    let original = serde_json::to_string(&text).unwrap();
    let escaped = format!("\"{}\"", "\\u0063".repeat(CommentKind::MAX_BYTES));
    let bytes = String::from_utf8(expected.clone())
        .unwrap()
        .replacen(&original, &escaped, 1)
        .into_bytes();
    assert!(bytes.len() > expected.len());
    assert_eq!(serde_json::from_slice::<Claim>(&bytes).unwrap(), owned);
    drop(owned);
    assert_bounded_claim(&bytes, &expected, 16384, "claim_escaped");
}

#[test]
fn a_stored_claim_validates_a_large_integer_without_constructing_big_integer_metadata() {
    use precision_claims::DataTypeAssertion;
    use precision_types::IntegerValue;

    let owned = claim_with_value(
        0x1000,
        FactValue::DataType {
            assertion: DataTypeAssertion::ObservedInteger {
                value: IntegerValue::from_canonical_bytes_be(&vec![1; 65537]).unwrap(),
            },
        },
    );
    let bytes = encode_record(&owned).unwrap();
    assert_eq!(serde_json::from_slice::<Claim>(&bytes).unwrap(), owned);
    drop(owned);
    assert_bounded_claim(&bytes, &bytes, 32768, "claim_integer");
}

fn assert_workspace_refusal<Model: precision_wire_model::SourceModel>(bytes: &[u8]) {
    use precision_project_format::{
        CountSink, EmissionError, ModelSourceError, SourceDocument, emit_scoped,
    };
    use precision_resource_bounds::{ResourceBound, ResourceBoundError};
    use std::ops::ControlFlow;

    let bounds = ResourceBounds::builder().pass_memory_bytes(4096).build();
    let memory = ScopedMemory::new(&bounds);
    let sibling = memory.reserve(32).unwrap();
    let document = SourceDocument::parse(bytes, &memory).unwrap();
    let outcome = document.with_model::<Model, EmissionError>(&mut |value| {
        emit_scoped(value, EmissionMode::Record, &mut CountSink::default())?;
        Ok(ControlFlow::Continue(()))
    });
    assert!(
        matches!(outcome, Err(ModelSourceError::Source {
        source: SourceError::Admission {
            source: ResourceBoundError::LimitReached {
                bound: ResourceBound::PassMemory,
                limit: 4096,
                attempted,
            },
            ..
        }
    }) if attempted > 4096),
        "{outcome:?}"
    );
    assert_eq!(memory.retained_bytes(), 32);
    drop(sibling);
    assert_eq!(memory.retained_bytes(), 0);
}

fn assert_bounded_claim(bytes: &[u8], expected: &[u8], workspace_bytes: u64, label: &str) {
    fn assert_route<Model: precision_wire_model::SourceModel>(
        bytes: &[u8],
        expected: &[u8],
        workspace_bytes: u64,
        label: &str,
    ) {
        assert_workspace_refusal::<Model>(bytes);
        bounded_source::assert_bounded_source_with_workspace::<Model>(
            bytes,
            expected,
            workspace_bytes,
            4096,
            32,
            label,
        );
    }
    assert_route::<Claim>(bytes, expected, workspace_bytes, label);
    assert_route::<Buffered<Claim>>(bytes, expected, workspace_bytes, label);
    assert_route::<source_reference::Reference<Claim>>(bytes, expected, workspace_bytes, label);
}
