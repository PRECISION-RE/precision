//! Serde field defaults and omissions retain the declared conversion order.
#![forbid(unsafe_code)]
use precision_project_format::{CompareSink, CountSink, EmissionMode, SourceDocument, emit_scoped};
use precision_resource_bounds::ScopedMemory;
use precision_resource_bounds::{ResourceBound, ResourceBounds};
use precision_wire_model_derive::{WireModel, WireSource};
use serde::{Deserialize, Serialize};
use std::convert::Infallible;
use std::ops::ControlFlow;

#[path = "support/source_parity.rs"]
mod source_parity;

#[derive(Debug, Default)]
struct Unprojected;

#[derive(Debug, Serialize, Deserialize, WireModel, WireSource)]
#[wire(view = DefaultsView)]
#[wire_source(error = DefaultsSourceError)]
struct Defaults {
    required: u8,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    optional: Option<u16>,
    #[serde(skip)]
    skipped: Unprojected,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    values: Vec<u16>,
    #[serde(default)]
    flag: bool,
    #[serde(default)]
    text: String,
    #[serde(default, with = "precision_decimal_integer::decimal_string")]
    decimal: u64,
}

#[derive(Debug, Serialize, Deserialize, WireModel, WireSource)]
#[serde(deny_unknown_fields)]
#[wire(view = SkippedDeniedView)]
#[wire_source(error = SkippedDeniedSourceError)]
struct SkippedDenied {
    required: u8,
    #[serde(skip)]
    skipped: Unprojected,
}

#[test]
fn explicit_defaults_and_omission_follow_owned_object_and_positional_forms() {
    let owned: Defaults = serde_json::from_slice(br#"{"required":1}"#).unwrap();
    let _ = &owned.skipped;
    for bytes in [
        br#"{"required":1}"#.as_slice(),
        br#"{"required":1,"optional":null,"values":[]}"#.as_slice(),
        br#"{"required":1,"optional":9,"values":[1,2],"flag":true,"text":"x","decimal":"9"}"#
            .as_slice(),
        br"[1]".as_slice(),
        br#"[1,null,[],false,"","0"]"#.as_slice(),
        br#"[1,9,[1,2],true,"x","9"]"#.as_slice(),
        br#"{"skipped":["ignored",{"key":"\u00e9"}],"required":1}"#.as_slice(),
    ] {
        source_parity::parity::<Defaults>(bytes, &[EmissionMode::Record, EmissionMode::Identity]);
    }
}

#[test]
fn skipped_names_follow_unknown_policy_and_consume_no_positional_slot() {
    let owned: SkippedDenied = serde_json::from_slice(b"[1]").unwrap();
    let _ = &owned.skipped;
    source_parity::parity::<SkippedDenied>(b"[1]", &[EmissionMode::Record, EmissionMode::Identity]);
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    for (bytes, expected) in [
        (br#"{"required":1,"skipped":null}"#.as_slice(), "unknown"),
        (b"[1,0]".as_slice(), "extra"),
    ] {
        assert!(serde_json::from_slice::<SkippedDenied>(bytes).is_err());
        let document = SourceDocument::parse(bytes, &memory).unwrap();
        let error = document
            .with_model::<SkippedDenied, Infallible>(&mut |_| {
                panic!("invalid skipped input reached sink")
            })
            .unwrap_err();
        match (expected, error) {
            (
                "unknown",
                precision_project_format::ModelSourceError::Domain {
                    source:
                        precision_wire_model::ObjectModelError::Members(
                            precision_wire_model::CollectionSourceError::Element {
                                index: 1,
                                source: SkippedDeniedSourceError::Unknown { decoded_bytes: 7 },
                            },
                        ),
                },
            )
            | (
                "extra",
                precision_project_format::ModelSourceError::Domain {
                    source:
                        precision_wire_model::ObjectModelError::Members(
                            precision_wire_model::CollectionSourceError::Element {
                                index: 1,
                                source:
                                    SkippedDeniedSourceError::UnexpectedElement {
                                        expected_fields: 1,
                                        index: 1,
                                    },
                            },
                        ),
                },
            ) => {}
            (_, error) => panic!("wrong skipped-field refusal: {error:?}"),
        }
    }
}

#[test]
fn supplied_values_are_validated_before_any_omission_or_default_projection() {
    use precision_project_format::ModelSourceError;
    use precision_wire_model::{
        CollectionSourceError, ModelProjectionError, ObjectModelError, ScalarSourceError,
        SourceShape, SourceShapeError,
    };
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let bytes = br#"{"optional":"invalid","required":1}"#;
    assert!(serde_json::from_slice::<Defaults>(bytes).is_err());
    let document = SourceDocument::parse(bytes, &memory).unwrap();
    let mut effects = 0;
    let error = document
        .with_model::<Defaults, Infallible>(&mut |_| {
            effects += 1;
            Ok(ControlFlow::Continue(()))
        })
        .unwrap_err();
    assert_eq!(effects, 0);
    assert!(matches!(
        &error,
        ModelSourceError::Domain {
            source: ObjectModelError::Members(CollectionSourceError::Element {
                index: 0,
                source: DefaultsSourceError::Field1 { source: child },
            })
        } if matches!(
            child.as_ref(),
            ModelProjectionError::Domain {
                source: ModelProjectionError::Domain {
                    source: ScalarSourceError::Shape(SourceShapeError::Mismatch {
                        expected: SourceShape::Number,
                        found: SourceShape::Text
                    })
                }
            }
        )
    ));
    let bytes = br#"{"required":1,"values":[1,"invalid"]}"#;
    assert!(serde_json::from_slice::<Defaults>(bytes).is_err());
    let document = SourceDocument::parse(bytes, &memory).unwrap();
    let error = document
        .with_model::<Defaults, Infallible>(&mut |_| {
            panic!("invalid omitted sequence reached sink")
        })
        .unwrap_err();
    assert!(matches!(
        &error,
        ModelSourceError::Domain {
            source: ObjectModelError::Members(CollectionSourceError::Element {
                index: 1,
                source: DefaultsSourceError::Field2 { source: child },
            })
        } if matches!(
            child.as_ref(),
            ModelProjectionError::Domain {
                source: precision_wire_model::SequenceModelError::Elements(
                    CollectionSourceError::Element {
                        index: 1,
                        source: ModelProjectionError::Domain {
                            source: ScalarSourceError::Shape(SourceShapeError::Mismatch {
                                expected: SourceShape::Number,
                                found: SourceShape::Text
                            })
                        }
                    }
                )
            }
        )
    ));
}

#[test]
fn large_present_sequence_and_defaults_stay_within_measured_scratch() {
    let mut bytes = String::from("{\"required\":1,\"values\":[");
    for index in 0..20_000 {
        if index != 0 {
            bytes.push(',');
        }
        bytes.push('0');
    }
    bytes.push_str("]}");
    let owned: Defaults = serde_json::from_str(&bytes).unwrap();
    let expected = [
        (
            EmissionMode::Record,
            precision_project_format::encode_record(&owned).unwrap(),
        ),
        (
            EmissionMode::Identity,
            precision_project_format::encode_identity(&owned).unwrap(),
        ),
    ];
    let mut bounds = ResourceBounds::default();
    bounds.set_limit(ResourceBound::PassMemory, 16384);
    assert!(bytes.len() as u64 > bounds.limit(ResourceBound::PassMemory));
    let memory = ScopedMemory::new(&bounds);
    let measured = allocation_counter::measure(|| {
        let document = SourceDocument::parse(bytes.as_bytes(), &memory).unwrap();
        for (mode, expected) in &expected {
            document
                .with_model::<Defaults, Infallible>(&mut |value| {
                    let mut count = CountSink::default();
                    emit_scoped(value, *mode, &mut count).unwrap();
                    assert_eq!(count.count(), expected.len() as u64);
                    let mut compare = CompareSink::new(expected);
                    emit_scoped(value, *mode, &mut compare).unwrap();
                    compare.finish().unwrap();
                    Ok(ControlFlow::Continue(()))
                })
                .unwrap();
        }
    });
    assert!(
        measured.bytes_max <= 4096,
        "requested/Layout peak {measured:?}"
    );
    assert_eq!(memory.retained_bytes(), 0);
    eprintln!(
        "default/omission requested/Layout peak {} bytes",
        measured.bytes_max
    );
}

#[derive(Debug, Serialize, Deserialize, WireModel, WireSource)]
#[wire(view = DefaultBeforeRequiredView)]
#[wire_source(error = DefaultBeforeRequiredSourceError)]
struct DefaultBeforeRequired {
    #[serde(default)]
    flag: bool,
    required: u8,
}

#[test]
fn field_default_never_supplies_a_later_required_positional_slot() {
    for bytes in [br#"{"required":3}"#.as_slice(), b"[false,3]".as_slice()] {
        source_parity::parity::<DefaultBeforeRequired>(
            bytes,
            &[EmissionMode::Record, EmissionMode::Identity],
        );
    }
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    for (bytes, actual) in [(b"[]".as_slice(), 0), (b"[false]".as_slice(), 1)] {
        assert!(serde_json::from_slice::<DefaultBeforeRequired>(bytes).is_err());
        let document = SourceDocument::parse(bytes, &memory).unwrap();
        let error = document
            .with_model::<DefaultBeforeRequired, Infallible>(&mut |_| {
                panic!("missing required slot reached sink")
            })
            .unwrap_err();
        assert!(
            matches!(error, precision_project_format::ModelSourceError::Domain { source: precision_wire_model::ObjectModelError::Declaration { source: DefaultBeforeRequiredSourceError::MissingElement { expected_fields: 2, actual_fields } } } if actual_fields == actual)
        );
    }
}
