//! External enum representations retain declaration-owned payload stages.
#![forbid(unsafe_code)]
#![cfg(test)]
use precision_project_format::{EmissionMode, ModelSourceError, SourceDocument};
use precision_resource_bounds::ScopedMemory;
use precision_resource_bounds::{ResourceBound, ResourceBounds};
use precision_wire_model::{
    CollectionSourceError, ModelProjectionError, ObjectModelError, Projection, ScalarSourceError,
    SourceShape, SourceShapeError,
};
use precision_wire_model_derive::{WireModel, WireSource};
use serde::{Deserialize, Serialize};
use std::convert::Infallible;
use std::ops::ControlFlow;

#[path = "support/source_parity.rs"]
mod source_parity;

#[derive(Debug, Serialize, Deserialize, WireModel, WireSource)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
#[wire(view = ExternalView)]
#[wire_source(error = ExternalSourceError)]
enum External {
    Unit,
    #[serde(rename(serialize = "number-out", deserialize = "number-in"))]
    Number(u16),
    Nullable(Option<u16>),
    Named {
        #[serde(rename(serialize = "output", deserialize = "input"))]
        value: Option<u16>,
        #[serde(default)]
        enabled: bool,
    },
}

#[derive(Debug, Serialize, Deserialize, WireModel, WireSource)]
#[serde(rename_all = "snake_case")]
#[wire(view = UnitOnlyView)]
#[wire_source(error = UnitOnlySourceError)]
enum UnitOnly {
    First,
    SecondValue,
}

#[test]
fn external_payload_diagnostic_traversal_preserves_the_concrete_failure() {
    let mut failure = ObjectModelError::Declaration {
        source: ExternalSourceError::PayloadNumber {
            source: ModelProjectionError::Domain {
                source: ScalarSourceError::Integer {
                    target: "u16",
                    source: "65536".parse::<u16>().unwrap_err(),
                },
            },
        },
    };
    assert!(matches!(
        <External as precision_wire_model::SourceModel>::visit_source_failure_diagnostics(
            &mut failure,
            &mut |_| panic!("a scalar failure has no managed custody")
        ),
        Ok(ControlFlow::Continue(()))
    ));
    assert!(matches!(
        failure,
        ObjectModelError::Declaration {
            source: ExternalSourceError::PayloadNumber {
                source: ModelProjectionError::Domain {
                    source: ScalarSourceError::Integer { target: "u16", .. },
                }
            },
        }
    ));
}

#[test]
fn external_source_preserves_a_stop_during_member_selection() {
    #[derive(Debug)]
    struct Account;
    impl precision_wire_model::ScratchAccount for Account {
        fn reserve(
            &self,
            _: u64,
            _: u64,
        ) -> Result<precision_wire_model::SourceScratchReceipt, precision_wire_model::ScratchRefusal>
        {
            Ok(precision_wire_model::SourceScratchReceipt::raw())
        }
        fn release(&self, _: precision_wire_model::ReleaseToken, _: u64, _: u64) {}
        fn admit_entries(&self, _: u64) -> Result<(), precision_wire_model::ScratchRefusal> {
            Ok(())
        }
    }
    #[derive(Debug)]
    struct StoppingObject<'a>(&'a precision_wire_model::TypedFailureCapture);
    impl precision_wire_model::SourceProvider for StoppingObject<'_> {
        fn visit_source_position(
            &self,
            _: precision_wire_model::SourcePosition,
            _: &mut precision_wire_model::SourceVisitor<'_>,
        ) -> ControlFlow<()> {
            panic!("stopped payload")
        }
    }
    impl precision_wire_model::SourceObjectProvider for StoppingObject<'_> {
        fn visit_member_positions(
            &self,
            visitor: &mut dyn FnMut(
                precision_wire_model::WireText<'_>,
                precision_wire_model::SourcePosition,
            ) -> ControlFlow<()>,
        ) -> ControlFlow<()> {
            assert_eq!(self.0.capture(), Ok(true));
            visitor(
                precision_wire_model::WireText::Utf8("unit"),
                precision_wire_model::SourcePosition::new(0),
            )
        }
    }
    let account = Account;
    let context = precision_wire_model::SourceContext::charged(&account);
    let outcome = precision_wire_model::with_typed_failure_scope(|capture| {
        let object = StoppingObject(capture);
        let root = precision_wire_model::source_object_root(&object, &mut |source| {
            assert!(matches!(
                <External as precision_wire_model::SourceModel>::with_source(
                    &precision_wire_model::ModelOperation::raw(&context),
                    source,
                    &mut |_| panic!("stopped visitor")
                ),
                Ok(Projection::Stopped)
            ));
            ControlFlow::Break(())
        });
        assert!(root.is_break());
        Err::<(), _>(std::io::Error::from(std::io::ErrorKind::Interrupted))
    });
    assert!(
        matches!(outcome, Err(precision_wire_model::TypedFailureBoundaryError::Operation(source)) if source.kind() == std::io::ErrorKind::Interrupted)
    );
}

#[test]
fn external_unit_newtype_and_named_payloads_normalize_to_actual_owned_emission() {
    for bytes in [
        br#""unit""#.as_slice(),
        br#"{"unit":null}"#,
        br#"{"number-\u0069n":65535}"#,
        br#"{"named":{"input":1,"enabled":true}}"#,
        br#"{"named":{}}"#,
        br#"{"named":[null]}"#,
        br#"{"named":[65535,false]}"#,
    ] {
        source_parity::parity::<External>(bytes, &[EmissionMode::Record, EmissionMode::Identity]);
    }
    for bytes in [br#""first""#.as_slice(), br#"{"second_value":null}"#] {
        source_parity::parity::<UnitOnly>(bytes, &[EmissionMode::Record, EmissionMode::Identity]);
    }
}

#[test]
fn external_envelope_and_payload_failures_are_typed_before_consumer_effects() {
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    for (bytes, category) in [
        (br"{}".as_slice(), "empty"),
        (br#"{"unit":1}"#, "unit"),
        (br#""number-in""#, "missing-payload"),
        (br#"{"unit":null,"unit":null}"#, "extra"),
        (
            br#"{"number-in":65536,"unit":null}"#,
            "payload-before-extra",
        ),
        (br#"{"unknown":null}"#, "unknown"),
    ] {
        assert!(serde_json::from_slice::<External>(bytes).is_err());
        let document = SourceDocument::parse(bytes, &memory).unwrap();
        let mut effects = 0;
        let error = document
            .with_model::<External, Infallible>(&mut |_| {
                effects += 1;
                Ok(ControlFlow::Continue(()))
            })
            .unwrap_err();
        assert_eq!(effects, 0);
        assert_external_failure(category, error);
    }
    assert_eq!(memory.retained_bytes(), 0);
}

fn assert_external_failure(
    category: &str,
    error: ModelSourceError<
        precision_resource_bounds::ResourceBoundError,
        ObjectModelError<ExternalSourceError>,
        Infallible,
    >,
) {
    match (category, error) {
        (
            "empty",
            ModelSourceError::Domain {
                source:
                    ObjectModelError::Declaration {
                        source: ExternalSourceError::MissingVariant,
                    },
            },
        )
        | (
            "unit",
            ModelSourceError::Domain {
                source:
                    ObjectModelError::Members(CollectionSourceError::Element {
                        index: 0,
                        source:
                            ExternalSourceError::UnitPayload {
                                variant: "unit",
                                source:
                                    SourceShapeError::Mismatch {
                                        expected: SourceShape::Null,
                                        found: SourceShape::Number,
                                    },
                            },
                    }),
            },
        )
        | (
            "missing-payload",
            ModelSourceError::Domain {
                source:
                    ObjectModelError::Declaration {
                        source:
                            ExternalSourceError::MissingPayload {
                                variant: "number-in",
                            },
                    },
            },
        )
        | (
            "extra",
            ModelSourceError::Domain {
                source:
                    ObjectModelError::Members(CollectionSourceError::Element {
                        index: 1,
                        source: ExternalSourceError::UnexpectedMember,
                    }),
            },
        )
        | (
            "unknown",
            ModelSourceError::Domain {
                source:
                    ObjectModelError::Members(CollectionSourceError::Element {
                        index: 0,
                        source: ExternalSourceError::Unknown { decoded_bytes: 7 },
                    }),
            },
        ) => {}
        (
            "payload-before-extra",
            ModelSourceError::Domain {
                source:
                    ObjectModelError::Members(CollectionSourceError::Element {
                        index: 0,
                        source:
                            ExternalSourceError::PayloadNumber {
                                source:
                                    ModelProjectionError::Domain {
                                        source:
                                            ScalarSourceError::Integer {
                                                target: "u16",
                                                source,
                                            },
                                    },
                            },
                    }),
            },
        ) => assert_eq!(source.kind(), &std::num::IntErrorKind::PosOverflow),
        (_, error) => panic!("incorrect external enum stage: {error:?}"),
    }
}

#[test]
fn named_variant_payloads_preserve_positional_arity_and_late_field_causes() {
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    for (bytes, category) in [
        (br#"{"named":[]}"#.as_slice(), "short"),
        (br#"{"named":[null,true,false]}"#, "extra"),
        (br#"{"named":[null,1]}"#, "late"),
    ] {
        assert!(serde_json::from_slice::<External>(bytes).is_err());
        let document = SourceDocument::parse(bytes, &memory).unwrap();
        let mut effects = 0;
        let error = document
            .with_model::<External, Infallible>(&mut |_| {
                effects += 1;
                Ok(ControlFlow::Continue(()))
            })
            .unwrap_err();
        assert_eq!(effects, 0);
        let ModelSourceError::Domain {
            source:
                ObjectModelError::Members(CollectionSourceError::Element {
                    index: 0,
                    source:
                        ExternalSourceError::PayloadNamed {
                            source: ModelProjectionError::Domain { source },
                        },
                }),
        } = error
        else {
            panic!("incorrect named payload stage: {error:?}")
        };
        match (category, source) {
            (
                "short",
                ObjectModelError::Declaration {
                    source:
                        ExternalSourceErrorNamedPayload::MissingElement {
                            expected_fields: 2,
                            actual_fields: 0,
                        },
                },
            )
            | (
                "extra",
                ObjectModelError::Members(CollectionSourceError::Element {
                    index: 2,
                    source:
                        ExternalSourceErrorNamedPayload::UnexpectedElement {
                            expected_fields: 2,
                            index: 2,
                        },
                }),
            ) => {}
            (
                "late",
                ObjectModelError::Members(CollectionSourceError::Element {
                    index: 1,
                    source: ExternalSourceErrorNamedPayload::Field1 { source: child },
                }),
            ) if matches!(
                *child,
                ModelProjectionError::Domain {
                    source: ScalarSourceError::Shape(SourceShapeError::Mismatch {
                        expected: SourceShape::Boolean,
                        found: SourceShape::Number
                    })
                }
            ) => {}
            (_, source) => panic!("incorrect payload arity/conversion: {source:?}"),
        }
    }
}

#[test]
fn external_replay_stop_and_unwind_leave_fresh_projection_usable() {
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let document = SourceDocument::parse(br#"{"named":{"input":2}}"#, &memory).unwrap();
    assert_eq!(
        document
            .with_model::<External, Infallible>(&mut |_| Ok(ControlFlow::Break(())))
            .unwrap(),
        Projection::Stopped
    );
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _ = document.with_model::<External, Infallible>(&mut |_| {
            panic!("external normalized callback unwind")
        });
    }));
    assert!(result.is_err());
    assert_eq!(
        document
            .with_model::<External, Infallible>(&mut |_| Ok(ControlFlow::Continue(())))
            .unwrap(),
        Projection::Completed
    );
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn gigantic_unknown_variant_has_only_bounded_measure_context() {
    let name = "x".repeat(200_000);
    let bytes = format!("{{\"{name}\":null}}");
    let mut bounds = ResourceBounds::default();
    bounds.set_limit(ResourceBound::PassMemory, 4096);
    let memory = ScopedMemory::new(&bounds);
    let mut error = None;
    let measured = allocation_counter::measure(|| {
        let document = SourceDocument::parse(bytes.as_bytes(), &memory).unwrap();
        error = Some(
            document
                .with_model::<External, Infallible>(&mut |_| {
                    panic!("unknown variant reached consumer")
                })
                .unwrap_err(),
        );
    });
    assert!(
        matches!(
            &error,
            Some(ModelSourceError::Domain {
                source: ObjectModelError::Members(CollectionSourceError::Element {
                    index: 0,
                    source: ExternalSourceError::Unknown {
                        decoded_bytes: 200_000
                    }
                })
            })
        ),
        "{error:?}"
    );
    assert!(
        measured.bytes_max <= bounds.limit(ResourceBound::PassMemory),
        "requested/Layout peak {measured:?}"
    );
    assert_eq!(memory.retained_bytes(), 0);
    eprintln!(
        "unknown external variant requested/Layout peak {} bytes",
        measured.bytes_max
    );
}

#[test]
fn nullable_newtype_requires_an_external_payload_even_when_its_value_is_null() {
    for bytes in [br#"{"nullable":null}"#.as_slice(), br#"{"nullable":7}"#] {
        source_parity::parity::<External>(bytes, &[EmissionMode::Record, EmissionMode::Identity]);
    }
    assert!(serde_json::from_slice::<External>(br#""nullable""#).is_err());
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let document = SourceDocument::parse(br#""nullable""#, &memory).unwrap();
    let mut effects = 0;
    let error = document
        .with_model::<External, Infallible>(&mut |_| {
            effects += 1;
            Ok(ControlFlow::Continue(()))
        })
        .unwrap_err();
    assert!(matches!(
        error,
        ModelSourceError::Domain {
            source: ObjectModelError::Declaration {
                source: ExternalSourceError::MissingPayload {
                    variant: "nullable"
                }
            }
        }
    ));
    assert_eq!(effects, 0);
}

mod shadowed_standard_text {
    use super::{Deserialize, EmissionMode, Serialize, WireModel, WireSource, source_parity};

    struct String;
    struct Option;
    struct Result;
    enum LocalVariants {
        Some,
        None,
        Ok,
        Err,
    }
    use LocalVariants::{Err, None, Ok, Some};

    #[derive(Debug, Serialize, Deserialize, WireModel, WireSource)]
    #[wire(view = ShadowedView)]
    #[wire_source(error = ShadowedSourceError)]
    enum Shadowed {
        Unit,
        Value(u8),
        Named {
            required: u8,
            optional: ::std::option::Option<u16>,
        },
    }

    #[derive(Debug, Serialize, Deserialize, WireModel, WireSource)]
    #[wire(view = WrappedView)]
    #[wire_source(error = WrappedSourceError)]
    struct Wrapped(u16);

    #[test]
    fn generated_projection_uses_standard_owners_despite_local_prelude_names() {
        ::std::hint::black_box((String, Option, Result, Some, None, Ok, Err));
        for bytes in [
            br#""Unit""#.as_slice(),
            br#"{"Unit":null}"#,
            br#"{"Value":2}"#,
            br#"{"Named":{"required":1}}"#,
        ] {
            source_parity::parity::<Shadowed>(
                bytes,
                &[EmissionMode::Record, EmissionMode::Identity],
            );
        }
        source_parity::parity::<Wrapped>(b"2", &[EmissionMode::Record, EmissionMode::Identity]);
    }
}
