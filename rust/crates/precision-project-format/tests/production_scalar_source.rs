//! Production scalar owners and generated wrappers preserve typed source semantics.
#![forbid(unsafe_code)]
use precision_binary_model::{InputIdentity, InputIdentityParseError, InputIdentitySourceError};
use precision_claims::{NamespaceId, Producer};
use precision_project_format::{EmissionMode, ModelSourceError, SourceDocument};
use precision_resource_bounds::ResourceBounds;
use precision_resource_bounds::ScopedMemory;
use precision_wire_model::{CharacterVisitor, WireCharacters, WireText};
use precision_wire_model_derive::{WireModel, WireSource};
use serde::{Deserialize, Serialize};
use std::convert::Infallible;
use std::ops::ControlFlow;

#[path = "support/source_parity.rs"]
mod source_parity;

#[derive(Debug, Serialize, Deserialize, WireModel, WireSource)]
#[serde(transparent)]
#[wire(view = DecimalWrapperView)]
#[wire_source(error = DecimalWrapperSourceError)]
struct DecimalWrapper(#[serde(with = "precision_decimal_integer::decimal_string")] u64);

#[derive(Debug, Serialize, Deserialize, WireModel, WireSource)]
#[serde(transparent)]
#[wire(view = TransparentOptionView)]
#[wire_source(error = TransparentOptionSourceError)]
struct TransparentOption(Option<u16>);

#[derive(Debug, Serialize, Deserialize, WireModel, WireSource)]
#[wire(view = OptionalWrapperFieldView)]
#[wire_source(error = OptionalWrapperFieldSourceError)]
struct OptionalWrapperField {
    wrapped: TransparentOption,
}

#[derive(Debug, Serialize, Deserialize, WireModel, WireSource)]
#[wire(view = DecimalFieldView)]
#[wire_source(error = DecimalFieldSourceError)]
struct DecimalField {
    #[serde(with = "precision_decimal_integer::decimal_string")]
    value: u64,
}

#[test]
fn real_identity_namespace_and_producer_match_both_owned_modes() {
    let plain = format!("\"{}\"", "a".repeat(64));
    let escaped = format!(r#""{}""#, r"\u0061".repeat(64));
    for bytes in [plain.as_bytes(), escaped.as_bytes()] {
        source_parity::parity::<InputIdentity>(
            bytes,
            &[EmissionMode::Record, EmissionMode::Identity],
        );
        source_parity::parity::<NamespaceId>(
            bytes,
            &[EmissionMode::Record, EmissionMode::Identity],
        );
    }
    for bytes in [
        br#"{"name":"native-\u00e9","version":"1.2.3"}"#.as_slice(),
        br#"{"version":"preview build","name":"custom"}"#.as_slice(),
    ] {
        source_parity::parity::<Producer>(bytes, &[EmissionMode::Record, EmissionMode::Identity]);
    }
}

#[test]
fn declared_transparent_decimal_and_implicit_option_paths_preserve_serde() {
    for bytes in [
        br#""0""#.as_slice(),
        br#""18446744073709551615""#.as_slice(),
    ] {
        source_parity::parity::<DecimalWrapper>(
            bytes,
            &[EmissionMode::Record, EmissionMode::Identity],
        );
    }
    source_parity::parity::<DecimalField>(
        br#"{"value":"18446744073709551615"}"#,
        &[EmissionMode::Record, EmissionMode::Identity],
    );
    source_parity::parity::<OptionalWrapperField>(
        b"{}",
        &[EmissionMode::Record, EmissionMode::Identity],
    );
}

#[test]
fn actual_identity_predicate_remains_a_walkable_typed_cause() {
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    for spelling in ["A".repeat(64), "g".repeat(64), "é".repeat(32)] {
        let bytes = serde_json::to_vec(&spelling).unwrap();
        assert!(serde_json::from_slice::<NamespaceId>(&bytes).is_err());
        let document = SourceDocument::parse(&bytes, &memory).unwrap();
        let mut effects = 0;
        let error = document
            .with_model::<NamespaceId, Infallible>(&mut |_| {
                effects += 1;
                Ok(ControlFlow::Continue(()))
            })
            .unwrap_err();
        assert_eq!(effects, 0);
        let mut cause: Option<&(dyn std::error::Error + 'static)> = Some(&error);
        let mut original = false;
        while let Some(current) = cause {
            original |= matches!(
                current.downcast_ref::<InputIdentityParseError>(),
                Some(InputIdentityParseError::NotLowercaseHexadecimal)
            );
            cause = current.source();
        }
        assert!(original, "original scalar source chain: {error:?}");
    }
    let document = SourceDocument::parse(br#"{"name":"valid","version":""}"#, &memory).unwrap();
    let error = document
        .with_model::<Producer, Infallible>(&mut |_| panic!("invalid version reached sink"))
        .unwrap_err();
    assert!(
        matches!(&error, ModelSourceError::Domain { source: precision_wire_model::ObjectModelError::Members(precision_wire_model::CollectionSourceError::Element { index: 1, source: precision_claims::ProducerSourceError::Field1 { source: child } }) } if matches!(**child, precision_wire_model::ModelProjectionError::Domain { source: precision_bounded_text::BoundedTextSourceError::Validation(precision_bounded_text::TextValueError::Empty { .. }) }))
    );
}

#[derive(Debug, Clone, Copy)]
enum Completion {
    Completed,
    Stopped,
}
#[derive(Debug, bon::Builder)]
struct FalseLength {
    actual: usize,
    completion: Completion,
}
impl WireCharacters for FalseLength {
    fn utf8_len(&self) -> usize {
        64
    }
    fn visit_characters(&self, visitor: &mut CharacterVisitor<'_>) -> ControlFlow<()> {
        for _ in 0..self.actual {
            visitor('a')?;
        }
        match self.completion {
            Completion::Stopped => ControlFlow::Break(()),
            Completion::Completed => ControlFlow::Continue(()),
        }
    }
}

#[test]
fn safe_character_producers_cannot_panic_or_fabricate_scalar_validity() {
    let error = InputIdentity::parse_source_text(WireText::Characters(
        &FalseLength::builder()
            .actual(65)
            .completion(Completion::Completed)
            .build(),
    ))
    .unwrap_err();
    assert!(matches!(
        error,
        InputIdentitySourceError::DecodedLengthExceeded {
            announced: 64,
            attempted: 65
        }
    ));
    let error = InputIdentity::parse_source_text(WireText::Characters(
        &FalseLength::builder()
            .actual(63)
            .completion(Completion::Completed)
            .build(),
    ))
    .unwrap_err();
    assert!(matches!(
        error,
        InputIdentitySourceError::DecodedLengthIncomplete {
            announced: 64,
            actual: 63
        }
    ));
    let error = InputIdentity::parse_source_text(WireText::Characters(
        &FalseLength::builder()
            .actual(1)
            .completion(Completion::Stopped)
            .build(),
    ))
    .unwrap_err();
    assert!(matches!(error, InputIdentitySourceError::ProducerStopped));
    assert_eq!(
        InputIdentity::parse_source_text(WireText::Utf8(&"a".repeat(64))).unwrap(),
        ControlFlow::Continue("a".repeat(64).parse::<InputIdentity>().unwrap())
    );
}

#[derive(Debug, Serialize, Deserialize, WireModel, WireSource)]
#[wire(view = OrdinaryOptionView)]
#[wire_source(error = OrdinaryOptionSourceError)]
struct OrdinaryOption(Option<u16>);

#[derive(Debug, Serialize, Deserialize, WireModel, WireSource)]
#[wire(view = RequiredWrapperFieldView)]
#[wire_source(error = RequiredWrapperFieldSourceError)]
struct RequiredWrapperField {
    wrapped: OrdinaryOption,
}

#[test]
fn ordinary_newtype_and_transparent_missing_fields_follow_serde() {
    assert!(serde_json::from_slice::<RequiredWrapperField>(b"{}").is_err());
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let document = SourceDocument::parse(b"{}", &memory).unwrap();
    let mut effects = 0;
    let error = document
        .with_model::<RequiredWrapperField, Infallible>(&mut |_| {
            effects += 1;
            Ok(ControlFlow::Continue(()))
        })
        .unwrap_err();
    assert_eq!(effects, 0);
    assert!(matches!(
        error,
        ModelSourceError::Domain {
            source: precision_wire_model::ObjectModelError::Declaration {
                source: RequiredWrapperFieldSourceError::Missing { field: "wrapped" }
            }
        }
    ));
    source_parity::parity::<OptionalWrapperField>(
        b"{}",
        &[EmissionMode::Record, EmissionMode::Identity],
    );
    for bytes in [
        br#"{"wrapped":null}"#.as_slice(),
        br#"{"wrapped":19}"#.as_slice(),
    ] {
        source_parity::parity::<RequiredWrapperField>(
            bytes,
            &[EmissionMode::Record, EmissionMode::Identity],
        );
        source_parity::parity::<OptionalWrapperField>(
            bytes,
            &[EmissionMode::Record, EmissionMode::Identity],
        );
    }
}

#[test]
fn positional_transparent_optional_field_requires_a_slot_without_a_default() {
    assert!(serde_json::from_slice::<OptionalWrapperField>(b"[]").is_err());
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let document = SourceDocument::parse(b"[]", &memory).unwrap();
    let mut effects = 0;
    let refusal = document.with_model::<OptionalWrapperField, Infallible>(&mut |_| {
        effects += 1;
        Ok(ControlFlow::Continue(()))
    });
    assert!(matches!(
        refusal,
        Err(ModelSourceError::Domain {
            source: precision_wire_model::ObjectModelError::Declaration {
                source: OptionalWrapperFieldSourceError::MissingElement {
                    expected_fields: 1,
                    actual_fields: 0
                }
            }
        })
    ));
    assert_eq!(effects, 0);
    for bytes in [b"[null]".as_slice(), b"[19]".as_slice(), b"{}".as_slice()] {
        source_parity::parity::<OptionalWrapperField>(
            bytes,
            &[EmissionMode::Record, EmissionMode::Identity],
        );
    }
}
