//! Internal newtype payloads preserve owned object flattening and conversion stages.
#![cfg(test)]
#![forbid(unsafe_code)]

use precision_wire_model_derive::{WireModel, WireSource};
#[path = "support/source_parity.rs"]
mod source_parity;
use serde::{Deserialize, Serialize};

#[derive(
    Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, WireModel, WireSource,
)]
#[serde(deny_unknown_fields)]
#[wire_source(error = PayloadError, buffered_error = PayloadBufferedError)]
#[wire(view = PayloadView)]
struct Payload {
    value: u16,
    #[serde(default)]
    optional: Option<u8>,
}

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize, WireModel)]
#[serde(transparent)]
#[wire(view = GenericObjectView)]
struct GenericObject<T: Ord>(T);

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize, WireModel, WireSource)]
#[serde(tag = "kind", deny_unknown_fields)]
#[wire(view = InternalView)]
#[wire_source(error = InternalError, buffered_error = InternalBufferedError)]
enum Internal {
    Plain(Payload),
    Wrapped(GenericObject<Payload>),
}

#[test]
fn owned_internal_newtype_payload_acceptance_uses_the_child_decoder() {
    for (input, wrapped) in [
        (r#"{"kind":"Plain","value":7}"#, false),
        (r#"{"value":7,"optional":null,"kind":"Plain"}"#, false),
        (r#"["Plain",7]"#, false),
        (r#"["Plain",7,2]"#, false),
        (r#"{"kind":"Wrapped","value":7}"#, true),
        (r#"["Wrapped",7,null]"#, true),
    ] {
        let owned: Internal = serde_json::from_str(input).unwrap();
        let value = match &owned {
            Internal::Plain(value) | Internal::Wrapped(GenericObject(value)) => value,
        };
        assert_eq!(value.value, 7);
        assert_eq!(matches!(owned, Internal::Wrapped(_)), wrapped);
        let encoded = serde_json::to_value(&owned).unwrap();
        assert_eq!(encoded["kind"], if wrapped { "Wrapped" } else { "Plain" });
        assert_eq!(encoded["value"], 7);
        let modes = &[
            precision_project_format::EmissionMode::Record,
            precision_project_format::EmissionMode::Identity,
        ];
        source_parity::parity::<Internal>(input.as_bytes(), modes);
        source_parity::parity_as::<precision_wire_model::Buffered<Internal>, BufferedOwned>(
            input.as_bytes(),
            modes,
        );
    }
}

#[test]
fn owned_internal_newtype_refusals_preserve_the_child_field_contract() {
    for input in [
        r#"{"kind":"Plain","value":"bad"}"#,
        r#"{"kind":"Plain","value":7,"extra":1}"#,
        r#"["Plain"]"#,
        r#"["Plain",7,null,1]"#,
        r#"{"kind":"Wrapped","value":65536}"#,
        r#"{"kind":"Wrapped","value":7,"value":8}"#,
    ] {
        let error = serde_json::from_str::<Internal>(input).unwrap_err();
        assert_eq!(
            error.classify(),
            serde_json::error::Category::Data,
            "{input}: {error}"
        );
    }
}

impl<T: Ord + precision_wire_model::BufferedSourceModel> precision_wire_model::BufferedSourceModel
    for GenericObject<T>
{
    type Error = precision_wire_model::ModelProjectionError<T::Error>;
    fn visit_buffered_failure_diagnostics(
        source: &mut Self::Error,
        visitor: &mut precision_wire_model::SourceDiagnosticVisitor<'_>,
    ) -> Result<std::ops::ControlFlow<()>, precision_wire_model::SourceDiagnosticFinalizationError>
    {
        source.visit_diagnostics(T::visit_buffered_failure_diagnostics, visitor)
    }
    fn with_buffered_source(
        operation: &::precision_wire_model::ModelOperation<'_, '_, '_, Self::Error>,
        source: precision_wire_model::BufferedSource<'_>,
        visitor: &mut precision_wire_model::ModelVisitor<'_>,
    ) -> Result<precision_wire_model::Projection, Self::Error> {
        precision_fixtures::model_projection::project_buffered_model_source::<T>(
            operation.context(),
            source,
            visitor,
        )
    }
}

#[derive(Debug, Serialize, Deserialize, WireModel)]
#[serde(untagged)]
#[wire(view = BufferedOwnedView)]
enum BufferedOwned {
    Value(Internal),
}

#[test]
fn newtype_payload_stop_unwind_and_fresh_replay_remain_checked() {
    let bounds = precision_resource_bounds::ResourceBounds::default();
    let memory = precision_resource_bounds::ScopedMemory::new(&bounds);
    let bytes = br#"{"kind":"Wrapped","value":7}"#;
    let document = precision_project_format::SourceDocument::parse(bytes, &memory).unwrap();
    assert_eq!(
        document
            .with_model::<Internal, std::convert::Infallible>(&mut |_| Ok(
                std::ops::ControlFlow::Break(())
            ))
            .unwrap(),
        precision_wire_model::Projection::Stopped
    );
    assert!(
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _ = document.with_model::<Internal, std::convert::Infallible>(&mut |_| {
                panic!("internal newtype callback unwind")
            });
        }))
        .is_err()
    );
    source_parity::parity::<Internal>(
        bytes,
        &[
            precision_project_format::EmissionMode::Record,
            precision_project_format::EmissionMode::Identity,
        ],
    );
    assert_eq!(memory.retained_bytes(), 0);
}

#[derive(Debug, Serialize, WireModel)]
#[wire(view = TruthfulObjectView)]
struct TruthfulObject {
    value: u16,
}

#[derive(Debug, Clone, Copy)]
enum FaultTiming {
    None,
    BeforeShape,
    AfterShape,
    AfterModel,
}

#[derive(Debug)]
struct Zero;
impl precision_wire_model::SourceValue for Zero {
    fn visit_source_root(
        &self,
        _: &mut precision_wire_model::SourceVisitor<'_>,
    ) -> std::ops::ControlFlow<()> {
        std::ops::ControlFlow::Continue(())
    }
}

#[derive(Debug)]
struct MalformedProjection(FaultTiming);
impl precision_wire_model::WireValue for MalformedProjection {
    fn visit_root(
        &self,
        visitor: &mut precision_wire_model::NodeVisitor<'_>,
    ) -> std::ops::ControlFlow<()> {
        if matches!(self.0, FaultTiming::BeforeShape) {
            assert!(
                precision_wire_model::visit_source_child(&Zero, &mut |_| {
                    std::ops::ControlFlow::Continue(())
                })
                .is_break()
            );
        }
        let flow = visitor(precision_wire_model::WireNode::Text(
            precision_wire_model::WireText::Utf8("not an object"),
        ));
        if matches!(self.0, FaultTiming::AfterShape) {
            assert!(
                precision_wire_model::visit_source_child(&Zero, &mut |_| {
                    std::ops::ControlFlow::Continue(())
                })
                .is_break()
            );
        }
        flow
    }
}
impl precision_wire_model::BufferedSourceModel for TruthfulObject {
    type Error = std::convert::Infallible;
    fn visit_buffered_failure_diagnostics(
        source: &mut Self::Error,
        _visitor: &mut precision_wire_model::SourceDiagnosticVisitor<'_>,
    ) -> Result<std::ops::ControlFlow<()>, precision_wire_model::SourceDiagnosticFinalizationError>
    {
        match *source {}
    }
    fn with_buffered_source(
        _operation: &::precision_wire_model::ModelOperation<'_, '_, '_, Self::Error>,
        source: precision_wire_model::BufferedSource<'_>,
        visitor: &mut precision_wire_model::ModelVisitor<'_>,
    ) -> Result<precision_wire_model::Projection, Self::Error> {
        let precision_wire_model::SourceNode::Object(object) = source.node() else {
            panic!("object fixture")
        };
        let mut timing = FaultTiming::None;
        let flow = object.visit_source_members(&mut |name, value| {
            if name
                .try_equals("timing")
                .unwrap()
                .continue_value()
                .expect("field name comparison must complete")
            {
                let projected = precision_wire_model::project_source(value, &mut |node| {
                    let precision_wire_model::SourceNode::Text(text) = node else {
                        panic!("text fixture")
                    };
                    timing = if text
                        .try_equals("after")
                        .unwrap()
                        .continue_value()
                        .expect("tag comparison must complete")
                    {
                        FaultTiming::AfterShape
                    } else if text
                        .try_equals("before")
                        .unwrap()
                        .continue_value()
                        .expect("tag comparison must complete")
                    {
                        FaultTiming::BeforeShape
                    } else if text
                        .try_equals("model-after")
                        .unwrap()
                        .continue_value()
                        .expect("tag comparison must complete")
                    {
                        FaultTiming::AfterModel
                    } else {
                        FaultTiming::None
                    };
                    std::ops::ControlFlow::Continue(())
                })
                .unwrap();
                assert_eq!(projected, precision_wire_model::Projection::Completed);
            }
            std::ops::ControlFlow::Continue(())
        });
        assert!(flow.is_continue());
        let flow = visitor(&MalformedProjection(timing));
        if matches!(timing, FaultTiming::AfterModel) {
            assert!(
                precision_wire_model::visit_source_child(&Zero, &mut |_| {
                    std::ops::ControlFlow::Continue(())
                })
                .is_break()
            );
        }
        Ok(flow.into())
    }
}

#[derive(WireSource)]
#[serde(tag = "kind")]
#[wire_source(error = ShapeSourceError)]
enum ShapeModel {
    Bad(TruthfulObject),
}

fn has_payload_shape(mut error: &(dyn std::error::Error + 'static)) -> bool {
    loop {
        if matches!(
            error.downcast_ref::<ShapeSourceError>(),
            Some(ShapeSourceError::NormalizedNotObject)
        ) {
            return true;
        }
        let Some(source) = error.source() else {
            return false;
        };
        error = source;
    }
}

fn has_zero_root(mut error: &(dyn std::error::Error + 'static)) -> bool {
    loop {
        if matches!(
            error.downcast_ref::<precision_wire_model::ProjectionError>(),
            Some(precision_wire_model::ProjectionError::ZeroRoot)
        ) {
            return true;
        }
        let Some(source) = error.source() else {
            return false;
        };
        error = source;
    }
}

#[test]
fn malformed_child_shape_refusal_precedes_a_later_child_protocol_fault() {
    let ShapeModel::Bad(value) = ShapeModel::Bad(TruthfulObject { value: 1 });
    assert_eq!(value.value, 1);
    let bounds = precision_resource_bounds::ResourceBounds::default();
    let memory = precision_resource_bounds::ScopedMemory::new(&bounds);
    for timing in ["none", "after"] {
        let bytes = format!(r#"{{"kind":"Bad","timing":"{timing}"}}"#);
        let document =
            precision_project_format::SourceDocument::parse(bytes.as_bytes(), &memory).unwrap();
        let mut effects = 0;
        let error = document
            .with_model::<ShapeModel, std::convert::Infallible>(&mut |_| {
                effects += 1;
                Ok(std::ops::ControlFlow::Continue(()))
            })
            .unwrap_err();
        assert!(has_payload_shape(&error), "{timing}: {error:?}");
        assert_eq!(effects, 0);
    }
    let valid =
        precision_project_format::SourceDocument::parse(br#"{"kind":"Plain","value":7}"#, &memory)
            .unwrap();
    let mut effects = 0;
    assert_eq!(
        valid
            .with_model::<Internal, std::convert::Infallible>(&mut |_| {
                effects += 1;
                Ok(std::ops::ControlFlow::Continue(()))
            })
            .unwrap(),
        precision_wire_model::Projection::Completed
    );
    assert_eq!(effects, 1);
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn earlier_child_protocol_refusal_precedes_shape_and_leaves_fresh_reuse() {
    let bounds = precision_resource_bounds::ResourceBounds::default();
    let memory = precision_resource_bounds::ScopedMemory::new(&bounds);
    let document = precision_project_format::SourceDocument::parse(
        br#"{"kind":"Bad","timing":"before"}"#,
        &memory,
    )
    .unwrap();
    let mut effects = 0;
    let error = document
        .with_model::<ShapeModel, std::convert::Infallible>(&mut |_| {
            effects += 1;
            Ok(std::ops::ControlFlow::Continue(()))
        })
        .unwrap_err();
    assert!(has_zero_root(&error), "{error:?}");
    assert!(!has_payload_shape(&error));
    assert_eq!(effects, 0);
    let valid =
        precision_project_format::SourceDocument::parse(br#"{"kind":"Plain","value":7}"#, &memory)
            .unwrap();
    assert_eq!(
        valid
            .with_model::<Internal, std::convert::Infallible>(&mut |_| {
                effects += 1;
                Ok(std::ops::ControlFlow::Continue(()))
            })
            .unwrap(),
        precision_wire_model::Projection::Completed
    );
    assert_eq!(effects, 1);
}

#[test]
fn malformed_child_shape_refusal_precedes_a_later_model_producer_fault() {
    let bounds = precision_resource_bounds::ResourceBounds::default();
    let memory = precision_resource_bounds::ScopedMemory::new(&bounds);
    let document = precision_project_format::SourceDocument::parse(
        br#"{"kind":"Bad","timing":"model-after"}"#,
        &memory,
    )
    .unwrap();
    let mut effects = 0;
    let error = document
        .with_model::<ShapeModel, std::convert::Infallible>(&mut |_| {
            effects += 1;
            Ok(std::ops::ControlFlow::Continue(()))
        })
        .unwrap_err();
    assert!(has_payload_shape(&error), "{error:?}");
    assert_eq!(effects, 0);
}

fn find_cause<'error, E: std::error::Error + 'static>(
    mut error: &'error (dyn std::error::Error + 'static),
) -> Option<&'error E> {
    loop {
        if let Some(cause) = error.downcast_ref::<E>() {
            return Some(cause);
        }
        let source = error.source()?;
        error = source;
    }
}

#[derive(Clone, Copy, Debug)]
enum ChildRefusal {
    Shape,
    Unknown,
    MissingElement,
    UnexpectedElement,
    Overflow,
    Duplicate,
}

fn assert_child_refusal<S: precision_wire_model::SourceModel>(
    bytes: &[u8],
    expected: ChildRefusal,
) {
    let bounds = precision_resource_bounds::ResourceBounds::default();
    let memory = precision_resource_bounds::ScopedMemory::new(&bounds);
    let document = precision_project_format::SourceDocument::parse(bytes, &memory).unwrap();
    let mut effects = 0;
    let error = document
        .with_model::<S, std::convert::Infallible>(&mut |_| {
            effects += 1;
            Ok(std::ops::ControlFlow::Continue(()))
        })
        .unwrap_err();
    match expected {
        ChildRefusal::Shape => assert!(matches!(
            find_cause::<precision_wire_model::SourceShapeError>(&error),
            Some(precision_wire_model::SourceShapeError::Mismatch {
                expected: precision_wire_model::SourceShape::Number,
                found: precision_wire_model::SourceShape::Text
            })
        )),
        ChildRefusal::Unknown => assert!(matches!(
            find_cause::<PayloadBufferedError>(&error),
            Some(PayloadBufferedError::Unknown { decoded_bytes: 5 })
        )),
        ChildRefusal::MissingElement => assert!(matches!(
            find_cause::<PayloadBufferedError>(&error),
            Some(PayloadBufferedError::MissingElement {
                expected_fields: 2,
                actual_fields: 0
            })
        )),
        ChildRefusal::UnexpectedElement => assert!(matches!(
            find_cause::<PayloadBufferedError>(&error),
            Some(PayloadBufferedError::UnexpectedElement {
                expected_fields: 2,
                index: 2
            })
        )),
        ChildRefusal::Overflow => assert_eq!(
            find_cause::<std::num::ParseIntError>(&error)
                .unwrap()
                .kind(),
            &std::num::IntErrorKind::PosOverflow
        ),
        ChildRefusal::Duplicate => assert!(matches!(
            find_cause::<PayloadBufferedError>(&error),
            Some(PayloadBufferedError::Duplicate { field: "value" })
        )),
    }
    assert_eq!(effects, 0);
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn newtype_child_refusals_keep_exact_original_fields_kinds_and_no_consumer_effects() {
    for (bytes, expected) in [
        (
            br#"{"kind":"Plain","value":"bad"}"#.as_slice(),
            ChildRefusal::Shape,
        ),
        (
            br#"{"kind":"Plain","value":7,"extra":1}"#,
            ChildRefusal::Unknown,
        ),
        (br#"["Plain"]"#, ChildRefusal::MissingElement),
        (br#"["Plain",7,null,1]"#, ChildRefusal::UnexpectedElement),
        (
            br#"{"kind":"Wrapped","value":65536}"#,
            ChildRefusal::Overflow,
        ),
        (
            br#"{"kind":"Wrapped","value":7,"value":8}"#,
            ChildRefusal::Duplicate,
        ),
    ] {
        assert_child_refusal::<Internal>(bytes, expected);
        assert_child_refusal::<precision_wire_model::Buffered<Internal>>(bytes, expected);
    }
}
