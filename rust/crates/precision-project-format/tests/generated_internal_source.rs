//! Internal declarations preserve staged acquisition and inherited buffered conversion.
#![cfg(test)]
#![forbid(unsafe_code)]

use precision_project_format::{EmissionMode, SourceDocument};
use precision_resource_bounds::ScopedMemory;
use precision_resource_bounds::{
    DiagnosticContinuation, DiagnosticReservations, ResourceAdmission, ResourceBound,
    ResourceBoundError, ResourceBounds,
};
use precision_wire_model::{Buffered, Projection, SourceContract, SourceModel};
use precision_wire_model_derive::{WireModel, WireSource};
use serde::{Deserialize, Serialize};
use std::convert::Infallible;
use std::ops::ControlFlow;

#[path = "support/source_parity.rs"]
mod source_parity;

/// Declared internal variants used by finite owned/source controls.
#[derive(Debug, Serialize, Deserialize, WireModel, WireSource)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
#[wire(view = InternalView)]
#[wire_source(error = InternalSourceError, buffered_error = InternalBufferedError)]
pub enum Internal {
    /// Excluded from the deserializable ordinal set.
    #[serde(skip_deserializing)]
    Skipped,
    /// Unit payload with the owned internal-tag policy.
    Unit,
    #[serde(rename(serialize = "named-out", deserialize = "named-in"))]
    /// Named payload with declaration defaults and directional names.
    Named {
        /// Required finite integer field.
        #[serde(rename(serialize = "output", deserialize = "input"))]
        value: u16,
        /// Explicitly defaulted optional field.
        #[serde(default)]
        optional: Option<u16>,
    },
    /// Ordinary signed128 operation absent from Content decoding.
    Wide {
        /// Original signed integer.
        value: i128,
    },
    /// Ordinary unsigned128 operation absent from Content decoding.
    UnsignedWide {
        /// Original unsigned integer.
        value: u128,
    },
    /// Strict decimal text retains its lower-owner conversion.
    DecimalWide {
        /// Declared strict decimal string.
        #[serde(with = "precision_decimal_integer::decimal_string")]
        value: i128,
    },
}

#[derive(Debug, Serialize, Deserialize, WireModel, WireSource)]
#[serde(transparent)]
#[wire(view = OptionalWideView)]
#[wire_source(error = OptionalWideError)]
struct OptionalWide(Option<i128>);

#[derive(Debug, Serialize, Deserialize, WireModel, WireSource)]
#[serde(tag = "kind")]
#[wire(view = InheritedOptionalWideView)]
#[wire_source(error = InheritedOptionalWideError)]
enum InheritedOptionalWide {
    Value { value: OptionalWide },
}

#[derive(Debug, Serialize, Deserialize, WireModel, WireSource)]
#[serde(transparent)]
#[wire(view = ConstructedWideView)]
#[wire_source(error = ConstructedWideError, constructed)]
struct ConstructedWide(Option<i128>);

#[derive(Debug, Serialize, Deserialize, WireModel, WireSource)]
#[serde(tag = "kind")]
#[wire(view = ConstructedOptionalWideView)]
#[wire_source(error = ConstructedOptionalWideError, constructed)]
enum ConstructedOptionalWide {
    Value { value: ConstructedWide },
}

#[test]
fn internal_inspection_preserves_unknown_tag_and_nested_field_causes() {
    use precision_project_format::ModelSourceError;
    use precision_wire_model::SourceFailureClass;

    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    for bytes in [
        br#"{"kind":"absent"}"#.as_slice(),
        br#"{"kind":"named-in","input":"wrong"}"#,
    ] {
        let document = SourceDocument::parse(bytes, &memory).unwrap();
        let error = document
            .with_model::<Internal, Infallible>(&mut |_| Ok(ControlFlow::Continue(())))
            .unwrap_err();
        match error {
            ModelSourceError::Domain { source } => {
                assert_eq!(
                    Internal::classify_source_failure(&source),
                    SourceFailureClass::SemanticRejection
                );
            }
            other => panic!("expected internal model rejection, got {other:?}"),
        }
    }
}

#[test]
fn prior_typed_stop_precedes_borrowed_unprepared_source_refusal() {
    let context = precision_wire_model::SourceContext::refusing();
    let outcome = precision_wire_model::with_typed_failure_scope(|capture| {
        assert_eq!(capture.capture(), Ok(true));
        assert!(matches!(
            Internal::with_source(
                &precision_wire_model::ModelOperation::raw(&context),
                precision_wire_model::SourceNode::Null,
                &mut |_| panic!("stopped visitor")
            ),
            Ok(Projection::Stopped)
        ));
        Err::<(), _>(std::io::Error::from(std::io::ErrorKind::Interrupted))
    });
    assert!(
        matches!(outcome, Err(precision_wire_model::TypedFailureBoundaryError::Operation(source)) if source.kind() == std::io::ErrorKind::Interrupted)
    );
}

#[test]
fn typed_stop_during_internal_admission_precedes_refusal_and_delivery() {
    use precision_wire_model::{
        BufferedSourceError, BufferedSourceModel, ReleaseToken, ScratchAccount, ScratchRefusal,
        SourceNode, SourceValue, SourceVisitor, TypedFailureCapture,
    };
    use std::cell::Cell;

    #[derive(Debug)]
    struct NullSource;
    impl SourceValue for NullSource {
        fn visit_source_root(&self, visitor: &mut SourceVisitor<'_>) -> ControlFlow<()> {
            visitor(SourceNode::Null)
        }
        fn visit_buffered_source_root(
            &self,
            visitor: &mut SourceVisitor<'_>,
        ) -> Result<ControlFlow<()>, BufferedSourceError> {
            Ok(visitor(SourceNode::Null))
        }
    }

    #[derive(Debug)]
    struct StoppingAccount<'capture> {
        capture: &'capture TypedFailureCapture,
        refuse: bool,
        attempts: Cell<usize>,
        releases: Cell<usize>,
    }
    impl ScratchAccount for StoppingAccount<'_> {
        fn reserve(
            &self,
            _: u64,
            _: u64,
        ) -> Result<precision_wire_model::SourceScratchReceipt, ScratchRefusal> {
            self.attempts.set(self.attempts.get() + 1);
            assert_eq!(self.capture.capture(), Ok(true));
            if self.refuse {
                Err(ScratchRefusal)
            } else {
                Ok(precision_wire_model::SourceScratchReceipt::raw())
            }
        }
        fn release(&self, _: ReleaseToken, _: u64, _: u64) {
            self.releases.set(self.releases.get() + 1);
        }
        fn admit_entries(&self, _: u64) -> Result<(), ScratchRefusal> {
            panic!("stopped operation admits no entries")
        }
    }

    for refuse in [false, true] {
        let outcome = precision_wire_model::with_typed_failure_scope(|capture| {
            let account = StoppingAccount {
                capture,
                refuse,
                attempts: Cell::new(0),
                releases: Cell::new(0),
            };
            let context = precision_wire_model::SourceContext::charged(&account);
            let mut reached = false;
            let _ = precision_wire_model::acquire_source(&NullSource, &mut |source| {
                reached = true;
                assert!(matches!(
                    Internal::with_buffered_source(
                        &precision_wire_model::ModelOperation::raw(&context),
                        source,
                        &mut |_| panic!("stopped visitor")
                    ),
                    Ok(Projection::Stopped)
                ));
                ControlFlow::Break(())
            });
            assert!(reached);
            assert_eq!(account.attempts.get(), 1);
            assert_eq!(account.releases.get(), usize::from(!refuse));
            Err::<(), _>(std::io::Error::from(std::io::ErrorKind::Interrupted))
        });
        assert!(
            matches!(outcome, Err(precision_wire_model::TypedFailureBoundaryError::Operation(source)) if source.kind() == std::io::ErrorKind::Interrupted)
        );
    }
}

#[derive(Debug, Serialize, Deserialize, WireModel)]
#[serde(untagged)]
#[wire(view = BufferedOracleView)]
enum BufferedOracle {
    Value(Internal),
}

#[derive(Debug, Serialize, Deserialize, WireModel, WireSource)]
#[serde(tag = "$serde_json::private::Number")]
#[wire(view = NumericView)]
#[wire_source(error = NumericSourceError, buffered_error = NumericBufferedError)]
enum Numeric {
    #[serde(rename = "1e+0")]
    Exponent,
    #[serde(rename = "1.0")]
    Fraction,
    #[serde(rename = "-0")]
    NegativeZero,
    #[serde(rename = "18446744073709551616")]
    Wide,
}

#[test]
fn named_and_unit_variants_follow_actual_object_and_positional_forms() {
    assert_eq!(Internal::SOURCE_CONTRACT, SourceContract::Staged);
    let _ = Internal::Skipped;
    for bytes in [
        br#"{"kind":"named-in","input":1}"#.as_slice(),
        br#"["named-in",65535,null]"#,
        br#"["named-in",1]"#,
        br#"{"optional":2,"input":1,"kind":"named-in"}"#,
        br#"{"kind":"unit","ignored":{"value":[1]}}"#,
        br#"["unit"]"#,
    ] {
        source_parity::parity::<Internal>(bytes, &[EmissionMode::Record, EmissionMode::Identity]);
        source_parity::parity_as::<Buffered<Internal>, BufferedOracle>(
            bytes,
            &[EmissionMode::Record, EmissionMode::Identity],
        );
    }
    source_parity::parity::<Internal>(
        br#"{"kind":"decimal_wide","value":"170141183460469231731687303715884105727"}"#,
        &[EmissionMode::Record, EmissionMode::Identity],
    );
}

#[test]
fn direct_numeric_roots_receive_the_existing_virtual_map_before_tag_selection() {
    for bytes in [
        b"1e0".as_slice(),
        b"1E0",
        b"1.0",
        b"-0",
        b"18446744073709551616",
        br#"{"$serde_json::private::Number":"1e+0"}"#,
    ] {
        source_parity::parity::<Numeric>(bytes, &[EmissionMode::Record, EmissionMode::Identity]);
    }
}

#[test]
fn only_inherited_buffered_identifiers_accept_filtered_unsigned_ordinals() {
    for bytes in [
        br#"{"kind":0}"#.as_slice(),
        br#"{"kind":1,"input":7}"#,
        br"[1,7,null]",
    ] {
        assert!(serde_json::from_slice::<Internal>(bytes).is_err());
        source_parity::parity_as::<Buffered<Internal>, BufferedOracle>(
            bytes,
            &[EmissionMode::Record, EmissionMode::Identity],
        );
        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let document = SourceDocument::parse(bytes, &memory).unwrap();
        let mut effects = 0;
        assert!(
            document
                .with_model::<Internal, Infallible>(&mut |_| {
                    effects += 1;
                    Ok(ControlFlow::Continue(()))
                })
                .is_err()
        );
        assert_eq!(effects, 0);
    }
}

#[test]
fn payload_refusals_follow_complete_tag_acquisition_and_keep_zero_effects() {
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    for bytes in [
        br#"{"input":"bad"}"#.as_slice(),
        br#"{"input":"bad","kind":"named-in","kind":"named-in"}"#,
        br#"{"input":"bad","kind":"unknown"}"#,
        br#"{"kind":"named-in","input":1,"extra":2}"#,
        br#"["named-in"]"#,
        br#"["named-in",1,null,2]"#,
        br#"["unit",1]"#,
        br#"{"kind":"wide","value":1}"#,
        br#"{"kind":"unsigned_wide","value":0}"#,
    ] {
        assert!(serde_json::from_slice::<Internal>(bytes).is_err());
        let document = SourceDocument::parse(bytes, &memory).unwrap();
        let mut effects = 0;
        assert!(
            document
                .with_model::<Internal, Infallible>(&mut |_| {
                    effects += 1;
                    Ok(ControlFlow::Continue(()))
                })
                .is_err()
        );
        assert_eq!(effects, 0);
    }
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn caller_stop_unwind_and_fresh_replay_keep_the_generated_model_protocol() {
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let bytes = br#"{"kind":"named-in","input":1}"#;
    let document = SourceDocument::parse(bytes, &memory).unwrap();
    let mut effects = 0;
    assert_eq!(
        document
            .with_model::<Internal, Infallible>(&mut |_| {
                effects += 1;
                Ok(ControlFlow::Break(()))
            })
            .unwrap(),
        Projection::Stopped
    );
    assert_eq!(effects, 1);
    assert!(
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| document
            .with_model::<Internal, Infallible>(&mut |_| panic!(
                "internal generated callback unwind"
            ))))
        .is_err()
    );
    source_parity::parity::<Internal>(bytes, &[EmissionMode::Record, EmissionMode::Identity]);
    assert_eq!(memory.retained_bytes(), 0);
}

fn cause<'a, T: std::error::Error + 'static>(
    error: &'a (dyn std::error::Error + 'static),
) -> Option<&'a T> {
    let mut current = Some(error);
    while let Some(error) = current {
        if let Some(found) = error.downcast_ref::<T>() {
            return Some(found);
        }
        current = error.source();
    }
    None
}

#[test]
fn acquired_optional_wide_uses_the_child_operation_for_a_present_value() {
    fn assert_refusal<T: SourceModel>(
        admission: &dyn ResourceAdmission<Error = ResourceBoundError, Registration = ()>,
        bytes: &[u8],
    ) {
        let memory = ScopedMemory::new(admission);
        let document = SourceDocument::parse(bytes, &memory).unwrap();
        let error = document
            .with_model::<T, Infallible>(&mut |_| panic!("the wide operand was delivered"))
            .unwrap_err();
        assert!(
            matches!(
                cause::<precision_wire_model::BufferedOperationError>(&error),
                Some(
                    precision_wire_model::BufferedOperationError::UnsupportedInteger {
                        target: "i128"
                    }
                )
            ),
            "{error:?}"
        );
        assert_eq!(memory.retained_bytes(), 0);
    }
    let modes = [EmissionMode::Record, EmissionMode::Identity];
    source_parity::parity::<OptionalWide>(i128::MIN.to_string().as_bytes(), &modes);
    let absent = br#"{"kind":"Value","value":null}"#;
    source_parity::parity::<InheritedOptionalWide>(absent, &modes);
    source_parity::parity::<ConstructedOptionalWide>(absent, &modes);

    let present = br#"{"kind":"Value","value":1}"#;
    assert!(serde_json::from_slice::<InheritedOptionalWide>(present).is_err());
    assert!(serde_json::from_slice::<ConstructedOptionalWide>(present).is_err());
    let bounds = ResourceBounds::default();
    let raw = RawBounds(&bounds);
    let admissions: [&dyn ResourceAdmission<Error = ResourceBoundError, Registration = ()>; 2] =
        [&bounds, &raw];
    for admission in admissions {
        assert_refusal::<InheritedOptionalWide>(admission, present);
        assert_refusal::<ConstructedOptionalWide>(admission, present);
    }
}

struct RawBounds<'bounds>(&'bounds ResourceBounds);

impl ResourceAdmission for RawBounds<'_> {
    type Error = ResourceBoundError;
    type Registration = ();

    fn resource_refusal(&self, cause: Self::Error) -> Self::Error {
        cause
    }

    fn check(&self, bound: ResourceBound, attempted: u64) -> Result<(), Self::Error> {
        self.0.check(bound, attempted)
    }

    fn checked_total(
        &self,
        bound: ResourceBound,
        current: u64,
        additional: u64,
    ) -> Result<u64, Self::Error> {
        self.0.checked_total(bound, current, additional)
    }

    fn admit_source_scratch(
        &self,
        current: u64,
        additional: u64,
        registration: &mut (),
    ) -> Result<(), Self::Error> {
        self.0
            .admit_source_scratch(current, additional, registration)
    }

    fn prepare_diagnostic_retention(
        &self,
        reservations: DiagnosticReservations<'_, '_>,
        resume: &mut DiagnosticContinuation<'_>,
    ) -> Result<(), Self::Error> {
        self.0.prepare_diagnostic_retention(reservations, resume)
    }
}

#[test]
fn original_tag_and_payload_causes_are_walkable_before_any_sink_effect() {
    use precision_wire_model::{BufferedOperationError, TaggedSourceError};
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    for (bytes, category) in [
        (br#"{"input":"bad"}"#.as_slice(), 0),
        (br#"{"input":"bad","kind":"named-in","kind":"named-in"}"#, 1),
        (br#"{"input":"bad","kind":"unknown"}"#, 2),
        (br#"["unit",1]"#, 3),
        (br#"{"kind":"wide","value":1}"#, 4),
        (br#"{"kind":"unsigned_wide","value":0}"#, 5),
    ] {
        assert!(serde_json::from_slice::<Internal>(bytes).is_err());
        let document = SourceDocument::parse(bytes, &memory).unwrap();
        let mut effects = 0;
        let error = document
            .with_model::<Internal, Infallible>(&mut |_| {
                effects += 1;
                Ok(ControlFlow::Continue(()))
            })
            .unwrap_err();
        match category {
            0 => assert!(matches!(
                cause::<InternalSourceError>(&error),
                Some(InternalSourceError::Tag(TaggedSourceError::Missing {
                    name: "kind"
                }))
            )),
            1 => assert!(matches!(
                cause::<InternalSourceError>(&error),
                Some(InternalSourceError::Tag(TaggedSourceError::Duplicate {
                    name: "kind"
                }))
            )),
            2 => assert!(matches!(
                cause::<InternalSourceErrorIdentifier>(&error),
                Some(InternalSourceErrorIdentifier::Unknown { decoded_bytes: 7 })
            )),
            3 => assert!(matches!(
                cause::<InternalSourceError>(&error),
                Some(InternalSourceError::UnitElement)
            )),
            4 => assert!(matches!(
                cause::<BufferedOperationError>(&error),
                Some(BufferedOperationError::UnsupportedInteger { target: "i128" })
            )),
            5 => assert!(matches!(
                cause::<BufferedOperationError>(&error),
                Some(BufferedOperationError::UnsupportedInteger { target: "u128" })
            )),
            _ => panic!("unknown finite fixture category"),
        }
        assert_eq!(effects, 0);
    }
}

#[derive(Debug, Serialize, Deserialize, WireModel, WireSource)]
#[serde(tag = "kind", rename_all = "snake_case")]
#[wire(view = LenientView)]
#[wire_source(error = LenientSourceError, buffered_error = LenientBufferedError)]
enum Lenient {
    Number { value: u16 },
}

#[test]
fn complete_ordinary_acquisition_keeps_huge_ignored_numbers_without_a_length_cap() {
    let input = format!(
        r#"{{"kind":"number","value":1,"ignored":9e{}}}"#,
        "9".repeat(100_000)
    );
    source_parity::parity::<Lenient>(
        input.as_bytes(),
        &[EmissionMode::Record, EmissionMode::Identity],
    );
}

#[test]
fn tag_order_and_inherited_buffered_parent_preserve_actual_depth_precedence() {
    use precision_project_format::{ModelSourceError, SourceError};
    use precision_wire_model::TaggedSourceError;
    let deep = format!("{}0{}", "[".repeat(127), "]".repeat(127));
    let invalid_first = format!(r#"{{"kind":"unknown","ordinary":{deep}}}"#);
    let ordinary_first = format!(r#"{{"ordinary":{deep},"kind":"unknown"}}"#);
    let duplicate_first = format!(r#"{{"kind":"unit","kind":{deep}}}"#);
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let mut effects = 0;
    let invalid = SourceDocument::parse(invalid_first.as_bytes(), &memory).unwrap();
    let error = invalid
        .with_model::<Internal, Infallible>(&mut |_| {
            effects += 1;
            Ok(ControlFlow::Continue(()))
        })
        .unwrap_err();
    assert!(matches!(
        cause::<InternalSourceErrorIdentifier>(&error),
        Some(InternalSourceErrorIdentifier::Unknown { decoded_bytes: 7 })
    ));
    let inherited = invalid
        .with_model::<Buffered<Internal>, Infallible>(&mut |_| {
            effects += 1;
            Ok(ControlFlow::Continue(()))
        })
        .unwrap_err();
    assert!(matches!(
        inherited,
        ModelSourceError::Source {
            source: SourceError::BufferedDepth {
                consumed: 128,
                limit: 128,
                ..
            }
        }
    ));
    let ordinary = SourceDocument::parse(ordinary_first.as_bytes(), &memory).unwrap();
    let error = ordinary
        .with_model::<Internal, Infallible>(&mut |_| {
            effects += 1;
            Ok(ControlFlow::Continue(()))
        })
        .unwrap_err();
    assert!(matches!(
        error,
        ModelSourceError::Source {
            source: SourceError::BufferedDepth {
                consumed: 128,
                limit: 128,
                ..
            }
        }
    ));
    let duplicate = SourceDocument::parse(duplicate_first.as_bytes(), &memory).unwrap();
    let error = duplicate
        .with_model::<Internal, Infallible>(&mut |_| {
            effects += 1;
            Ok(ControlFlow::Continue(()))
        })
        .unwrap_err();
    assert!(matches!(
        cause::<InternalSourceError>(&error),
        Some(InternalSourceError::Tag(TaggedSourceError::Duplicate {
            name: "kind"
        }))
    ));
    assert_eq!(effects, 0);
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn invalid_numeric_identifiers_refuse_in_both_incoming_contracts_without_effects() {
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    for bytes in [
        br#"{"kind":5}"#.as_slice(),
        br#"{"kind":-1}"#,
        br#"{"kind":0.0}"#,
        br#"{"kind":0e0}"#,
        br#"{"kind":18446744073709551616}"#,
    ] {
        assert!(serde_json::from_slice::<Internal>(bytes).is_err());
        assert!(serde_json::from_slice::<BufferedOracle>(bytes).is_err());
        let document = SourceDocument::parse(bytes, &memory).unwrap();
        let mut effects = 0;
        assert!(
            document
                .with_model::<Internal, Infallible>(&mut |_| {
                    effects += 1;
                    Ok(ControlFlow::Continue(()))
                })
                .is_err()
        );
        let error = document
            .with_model::<Buffered<Internal>, Infallible>(&mut |_| {
                effects += 1;
                Ok(ControlFlow::Continue(()))
            })
            .unwrap_err();
        if bytes == br#"{"kind":5}"# {
            assert!(matches!(
                cause::<InternalBufferedErrorIdentifier>(&error),
                Some(InternalBufferedErrorIdentifier::Ordinal {
                    ordinal: 5,
                    variants: 5
                })
            ));
        }
        assert_eq!(effects, 0);
    }
    assert_eq!(memory.retained_bytes(), 0);
}
