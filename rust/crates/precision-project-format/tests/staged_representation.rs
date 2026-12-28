//! Checked format preparation is distinct from complete buffered acquisition.
#![cfg(test)]
#![forbid(unsafe_code)]

use precision_project_format::{
    ByteSink, EmissionMode, ModelSourceError, SourceDocument, SourceError, emit_scoped,
    encode_record,
};
use precision_resource_bounds::ResourceBounds;
use precision_resource_bounds::ScopedMemory;
use precision_wire_model::{
    Buffered, BufferedSource, BufferedSourceModel, ModelOperation, ModelProjectionError,
    ModelVisitError, ModelVisitor, Projection, ScalarSourceError, SourceContract, SourceNode,
    SourceShape, SourceShapeError, SourceStagingError, SourceValue, StagedSource,
    TaggedSourceError, TypedFailureCapture, WireNode, acquire_tagged_source,
    acquire_tagged_source_with_state_in, project, project_model_value,
    try_project_local_model_source, with_buffered_tagged_source_with_state_in,
};
use std::convert::Infallible;
use std::ops::ControlFlow;

#[derive(Debug)]
struct Echo;
impl Echo {
    fn prepared(
        context: &::precision_wire_model::SourceContext<'_>,
        source: SourceNode<'_>,
        visitor: &mut ModelVisitor<'_>,
    ) -> Result<Projection, ModelProjectionError<ScalarSourceError>> {
        if let SourceNode::Object(object) = source {
            let mut failure = None;
            let produced = object.visit_source_members(
                &mut |_, value| match project_model_value::<String, _>(context, value, visitor) {
                    Ok(outcome) => outcome.into(),
                    Err(error) => {
                        failure = Some(error);
                        ControlFlow::Break(())
                    }
                },
            );
            match failure {
                Some(error) => Err(error),
                None => Ok(produced.into()),
            }
        } else {
            match try_project_local_model_source::<String, Infallible>(
                context,
                source,
                &mut |value| Ok(visitor(value)),
            ) {
                Ok(projected) => Ok(projected),
                Err(ModelVisitError::Model(source)) => Err(source),
                Err(ModelVisitError::Visitor { source }) => match source {},
            }
        }
    }
}
impl precision_wire_model::SourceModel for Echo {
    type Error = ScalarSourceError;
    const SOURCE_CONTRACT: SourceContract = SourceContract::Staged;
    fn visit_source_failure_diagnostics(
        source: &mut Self::Error,
        visitor: &mut precision_wire_model::SourceDiagnosticVisitor<'_>,
    ) -> Result<ControlFlow<()>, precision_wire_model::SourceDiagnosticFinalizationError> {
        <String as precision_wire_model::SourceModel>::visit_source_failure_diagnostics(
            source, visitor,
        )
    }
    fn with_source(
        _operation: &ModelOperation<'_, '_, '_, Self::Error>,
        _: SourceNode<'_>,
        _: &mut ModelVisitor<'_>,
    ) -> Result<Projection, Self::Error> {
        panic!("staged input must not call the direct operation")
    }
    fn with_staged_source(
        operation: &ModelOperation<'_, '_, '_, ModelProjectionError<Self::Error>>,
        source: StagedSource<'_>,
        visitor: &mut ModelVisitor<'_>,
    ) -> Result<Projection, ModelProjectionError<Self::Error>> {
        Self::prepared(operation.context(), source.node(), visitor)
    }
}
impl BufferedSourceModel for Echo {
    type Error = ScalarSourceError;
    fn visit_buffered_failure_diagnostics(
        source: &mut Self::Error,
        visitor: &mut precision_wire_model::SourceDiagnosticVisitor<'_>,
    ) -> Result<ControlFlow<()>, precision_wire_model::SourceDiagnosticFinalizationError> {
        <Self as precision_wire_model::SourceModel>::visit_source_failure_diagnostics(
            source, visitor,
        )
    }
    fn with_buffered_source(
        operation: &ModelOperation<'_, '_, '_, Self::Error>,
        source: BufferedSource<'_>,
        visitor: &mut ModelVisitor<'_>,
    ) -> Result<Projection, Self::Error> {
        match Self::prepared(operation.context(), source.node(), visitor) {
            Ok(outcome) => Ok(outcome),
            Err(ModelProjectionError::Domain { source }) => Err(source),
            Err(error) => panic!("unexpected fixture protocol refusal: {error:?}"),
        }
    }
}

#[derive(Debug)]
struct MarkerOnly;
impl precision_wire_model::SourceModel for MarkerOnly {
    type Error = Infallible;
    const SOURCE_CONTRACT: SourceContract = SourceContract::Staged;
    fn visit_source_failure_diagnostics(
        source: &mut Self::Error,
        _visitor: &mut precision_wire_model::SourceDiagnosticVisitor<'_>,
    ) -> Result<ControlFlow<()>, precision_wire_model::SourceDiagnosticFinalizationError> {
        match *source {}
    }
    fn with_source(
        _operation: &ModelOperation<'_, '_, '_, Self::Error>,
        _: SourceNode<'_>,
        _: &mut ModelVisitor<'_>,
    ) -> Result<Projection, Self::Error> {
        panic!("a marker grants no staged operation")
    }
}
#[derive(Debug)]
struct Raw;
impl SourceValue for Raw {
    fn visit_source_root(
        &self,
        _: &mut precision_wire_model::SourceVisitor<'_>,
    ) -> ControlFlow<()> {
        panic!("incapable preparation must not call the raw operation")
    }
}

#[test]
fn raw_nodes_incapable_providers_and_marker_only_models_refuse_before_effects() {
    let account = precision_fixtures::SourceScratchAccount::new(4096);
    let context = precision_wire_model::SourceContext::charged(&account);
    let mut effects = 0;
    assert!(matches!(
        try_project_local_model_source::<Echo, Infallible>(
            &::precision_wire_model::SourceContext::refusing(),
            SourceNode::Number("1e0"),
            &mut |_| {
                effects += 1;
                Ok(ControlFlow::Continue(()))
            }
        ),
        Err(ModelVisitError::Model(ModelProjectionError::Staging {
            source: SourceStagingError::UnpreparedNode
        }))
    ));
    let incapable = project_model_value::<Echo, _>(&context, &Raw, &mut |_| {
        effects += 1;
        ControlFlow::Continue(())
    });
    assert!(
        matches!(
            incapable,
            Err(ModelProjectionError::Staging {
                source: SourceStagingError::UnavailableRoot
            })
        ),
        "{incapable:?}, original scratch refusal {:?}",
        account.refusal()
    );
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let document = SourceDocument::parse(b"1e0", &memory).unwrap();
    let error = document
        .with_model::<MarkerOnly, Infallible>(&mut |_| {
            effects += 1;
            Ok(ControlFlow::Continue(()))
        })
        .unwrap_err();
    assert!(
        matches!(error, ModelSourceError::Source { source: SourceError::Projection { source: precision_wire_model::ProjectionError::Staging(SourceStagingError::UnsupportedModel { target }) } } if target == std::any::type_name::<MarkerOnly>())
    );
    assert_eq!(effects, 0);
    assert_eq!(memory.retained_bytes(), 0);
}

fn output<T: precision_wire_model::SourceModel>(input: &[u8], expected: &impl serde::Serialize) {
    let expected = encode_record(expected).unwrap();
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let document = SourceDocument::parse(input, &memory).unwrap();
    let mut effects = 0;
    assert_eq!(
        document
            .with_model::<T, Infallible>(&mut |value| {
                let mut sink = ByteSink::default();
                emit_scoped(value, EmissionMode::Record, &mut sink).unwrap();
                assert_eq!(sink.into_bytes(), expected);
                effects += 1;
                Ok(ControlFlow::Continue(()))
            })
            .unwrap(),
        Projection::Completed
    );
    assert_eq!(effects, 1);
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn actual_root_and_nested_occurrences_use_the_format_numeric_representation() {
    for (input, expected) in [
        ("1e0", "1e+0"),
        ("1E-00", "1e-00"),
        ("-0", "-0"),
        ("18446744073709551616", "18446744073709551616"),
    ] {
        output::<Echo>(input.as_bytes(), &expected);
    }
    output::<Vec<Echo>>(br#"[1e0,2.0,"text"]"#, &vec!["1e+0", "2.0", "text"]);
    output::<Buffered<Vec<Echo>>>(br#"[1e0,2.0,"text"]"#, &vec!["1e+0", "2.0", "text"]);
}

fn tag_length(
    context: &::precision_wire_model::SourceContext<'_>,
    value: &dyn SourceValue,
) -> Result<ControlFlow<(), u64>, ModelProjectionError<ScalarSourceError>> {
    let mut length = 0;
    let outcome = project_model_value::<String, _>(context, value, &mut |value| {
        project(value, &mut |node| {
            let WireNode::Text(text) = node else {
                panic!("String model must emit text")
            };
            length = u64::try_from(text.utf8_len()).unwrap();
            ControlFlow::Continue(())
        })
        .unwrap();
        ControlFlow::Continue(())
    })?;
    Ok(match outcome {
        Projection::Completed => ControlFlow::Continue(length),
        Projection::Stopped => ControlFlow::Break(()),
    })
}
#[derive(Debug)]
struct Tagged<const READ_PAYLOAD: bool = false>;

impl<const READ_PAYLOAD: bool> Tagged<READ_PAYLOAD> {
    fn decode(
        context: &mut &precision_wire_model::SourceContext<'_>,
        source: &dyn SourceValue,
    ) -> Result<ControlFlow<(), u64>, ModelProjectionError<ScalarSourceError>> {
        tag_length(context, source)
    }

    #[expect(
        clippy::trivially_copy_pass_by_ref,
        reason = "the signature of the delivery it is passed as"
    )]
    fn deliver(
        _: &TypedFailureCapture,
        (context, visitor): &mut (
            &precision_wire_model::SourceContext<'_>,
            &mut ModelVisitor<'_>,
        ),
        length: &u64,
        payload: BufferedSource<'_>,
    ) -> ControlFlow<()> {
        if READ_PAYLOAD {
            let SourceNode::Object(object) = payload.node() else {
                panic!("expected tagged object payload");
            };
            return object.visit_source_members(&mut |name, occurrence| {
                assert!(matches!(
                    name.try_equals_in("ordinary", context),
                    Ok(ControlFlow::Continue(true))
                ));
                occurrence
                    .visit_buffered_source_root(&mut |node| {
                        Echo::prepared(context, node, visitor).unwrap().into()
                    })
                    .unwrap()
            });
        }
        visitor(length)
    }

    fn with_capture(
        operation: impl FnOnce(
            &TypedFailureCapture,
        ) -> Result<
            Projection,
            TaggedSourceError<ModelProjectionError<ScalarSourceError>>,
        >,
    ) -> Result<Projection, TaggedSourceError<ModelProjectionError<ScalarSourceError>>> {
        precision_wire_model::with_typed_failure_scope(operation).map_err(|source| match source {
            precision_wire_model::TypedFailureBoundaryError::Operation(source) => source,
            precision_wire_model::TypedFailureBoundaryError::Unreported => {
                TaggedSourceError::UnreportedTypedFailure
            }
        })
    }
}
fn visit_tagged_failure_diagnostics(
    source: &mut TaggedSourceError<ModelProjectionError<ScalarSourceError>>,
    visitor: &mut precision_wire_model::SourceDiagnosticVisitor<'_>,
) -> Result<ControlFlow<()>, precision_wire_model::SourceDiagnosticFinalizationError> {
    source.visit_diagnostics(
        |source, visitor| {
            source.visit_diagnostics(
                <String as precision_wire_model::SourceModel>::visit_source_failure_diagnostics,
                visitor,
            )
        },
        visitor,
    )
}

impl<const READ_PAYLOAD: bool> precision_wire_model::SourceModel for Tagged<READ_PAYLOAD> {
    type Error = TaggedSourceError<ModelProjectionError<ScalarSourceError>>;
    const SOURCE_CONTRACT: SourceContract = SourceContract::Staged;
    fn visit_source_failure_diagnostics(
        source: &mut Self::Error,
        visitor: &mut precision_wire_model::SourceDiagnosticVisitor<'_>,
    ) -> Result<ControlFlow<()>, precision_wire_model::SourceDiagnosticFinalizationError> {
        visit_tagged_failure_diagnostics(source, visitor)
    }
    fn with_source(
        _operation: &ModelOperation<'_, '_, '_, Self::Error>,
        _: SourceNode<'_>,
        _: &mut ModelVisitor<'_>,
    ) -> Result<Projection, Self::Error> {
        panic!("staged tagged entrance required")
    }
    fn with_staged_source(
        operation: &ModelOperation<'_, '_, '_, ModelProjectionError<Self::Error>>,
        source: StagedSource<'_>,
        visitor: &mut ModelVisitor<'_>,
    ) -> Result<Projection, ModelProjectionError<Self::Error>> {
        let context = operation.context();
        Self::with_capture(|capture| {
            acquire_tagged_source_with_state_in(
                context,
                capture,
                source.node(),
                "kind",
                context,
                Self::decode,
                (context, visitor),
                Self::deliver,
            )
        })
        .map_err(|source| ModelProjectionError::Domain { source })
    }
}
impl<const READ_PAYLOAD: bool> BufferedSourceModel for Tagged<READ_PAYLOAD> {
    type Error = TaggedSourceError<ModelProjectionError<ScalarSourceError>>;
    fn visit_buffered_failure_diagnostics(
        source: &mut Self::Error,
        visitor: &mut precision_wire_model::SourceDiagnosticVisitor<'_>,
    ) -> Result<ControlFlow<()>, precision_wire_model::SourceDiagnosticFinalizationError> {
        visit_tagged_failure_diagnostics(source, visitor)
    }
    fn with_buffered_source(
        operation: &ModelOperation<'_, '_, '_, Self::Error>,
        source: BufferedSource<'_>,
        visitor: &mut ModelVisitor<'_>,
    ) -> Result<Projection, Self::Error> {
        let context = operation.context();
        Self::with_capture(|capture| {
            with_buffered_tagged_source_with_state_in(
                context,
                capture,
                source,
                "kind",
                context,
                Self::decode,
                (context, visitor),
                Self::deliver,
            )
        })
    }
}

#[test]
fn staged_tag_conversion_precedes_later_acquisition_but_buffered_parent_acquires_first() {
    let deep = format!("{}0{}", "[".repeat(127), "]".repeat(127));
    let tag_first = format!("{{\"kind\":0,\"ordinary\":{deep}}}");
    let ordinary_first = format!("{{\"ordinary\":{deep},\"kind\":0}}");
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let mut effects = 0;
    let document = SourceDocument::parse(tag_first.as_bytes(), &memory).unwrap();
    let error = document
        .with_model::<Tagged, Infallible>(&mut |_| {
            effects += 1;
            Ok(ControlFlow::Continue(()))
        })
        .unwrap_err();
    assert!(matches!(
        error,
        ModelSourceError::Domain {
            source: TaggedSourceError::Tag {
                source: ModelProjectionError::Domain {
                    source: ScalarSourceError::Shape(SourceShapeError::Mismatch {
                        expected: SourceShape::Text,
                        found: SourceShape::Number
                    })
                }
            }
        }
    ));
    let error = document
        .with_model::<Buffered<Tagged>, Infallible>(&mut |_| {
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
    let document = SourceDocument::parse(ordinary_first.as_bytes(), &memory).unwrap();
    let error = document
        .with_model::<Tagged, Infallible>(&mut |_| {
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
    assert_eq!(effects, 0);
    assert_eq!(memory.retained_bytes(), 0);
    output::<Tagged>(br#"{"kind":"x","ordinary":1e0}"#, &1_u64);
}

#[test]
fn previously_acquired_tagged_payload_preserves_the_buffered_number_representation() {
    let input = br#"{"kind":"x","ordinary":1e0}"#;
    output::<Tagged<true>>(input, &"1e+0");
    output::<Buffered<Tagged<true>>>(input, &"1e+0");
}

#[test]
fn caller_stop_typed_error_and_unwind_leave_fresh_preparation_usable() {
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let document = SourceDocument::parse(b"1e0", &memory).unwrap();
    assert_eq!(
        document
            .with_model::<Echo, Infallible>(&mut |_| Ok(ControlFlow::Break(())))
            .unwrap(),
        Projection::Stopped
    );
    let error = document
        .with_model::<Echo, std::io::Error>(&mut |_| {
            Err(std::io::Error::new(
                std::io::ErrorKind::UnexpectedEof,
                String::from_utf8(vec![0xff]).unwrap_err(),
            ))
        })
        .unwrap_err();
    let ModelSourceError::Visitor { source } = error else {
        panic!("original caller failure")
    };
    assert_eq!(source.kind(), std::io::ErrorKind::UnexpectedEof);
    assert_eq!(
        source
            .get_ref()
            .unwrap()
            .downcast_ref::<std::string::FromUtf8Error>()
            .unwrap()
            .as_bytes(),
        &[0xff]
    );
    assert!(
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _ =
                document.with_model::<Echo, Infallible>(&mut |_| panic!("staged consumer unwind"));
        }))
        .is_err()
    );
    output::<Echo>(b"1e0", &"1e+0");
    assert_eq!(memory.retained_bytes(), 0);
}

#[derive(Debug)]
enum StagedProducer {
    Zero,
    Repeated,
    Continued,
    UnexplainedStop,
}
impl SourceValue for StagedProducer {
    fn visit_source_root(
        &self,
        _: &mut precision_wire_model::SourceVisitor<'_>,
    ) -> ControlFlow<()> {
        panic!("staged provider must use its explicit entrance")
    }
    fn visit_staged_source_root(
        &self,
        visitor: &mut precision_wire_model::SourceVisitor<'_>,
    ) -> Result<ControlFlow<()>, precision_wire_model::ProjectionError> {
        match self {
            Self::Zero => Ok(ControlFlow::Continue(())),
            Self::Repeated => {
                let _ = visitor(SourceNode::Null);
                Ok(visitor(SourceNode::Null))
            }
            Self::Continued => {
                let _ = visitor(SourceNode::Null);
                Ok(ControlFlow::Continue(()))
            }
            Self::UnexplainedStop => Ok(ControlFlow::Break(())),
        }
    }
}

#[test]
fn prepared_delivery_checks_zero_repeated_and_sticky_stop_before_second_effect() {
    use precision_wire_model::{ProjectionError, stage_source};
    for (provider, stopped, expected, expected_effects) in [
        (StagedProducer::Zero, false, ProjectionError::ZeroRoot, 0),
        (
            StagedProducer::Repeated,
            false,
            ProjectionError::RepeatedRoot,
            1,
        ),
        (
            StagedProducer::Continued,
            true,
            ProjectionError::ContinueAfterStop,
            1,
        ),
        (
            StagedProducer::UnexplainedStop,
            false,
            ProjectionError::ProducerStopped,
            0,
        ),
    ] {
        let mut effects = 0;
        assert_eq!(
            stage_source(&provider, &mut |_| {
                effects += 1;
                if stopped {
                    ControlFlow::Break(())
                } else {
                    ControlFlow::Continue(())
                }
            }),
            Err(expected)
        );
        assert_eq!(effects, expected_effects);
        output::<Echo>(b"1e0", &"1e+0");
    }
}

#[derive(Debug)]
struct NumericTag;
impl precision_wire_model::SourceModel for NumericTag {
    type Error = TaggedSourceError<ModelProjectionError<ScalarSourceError>>;
    const SOURCE_CONTRACT: SourceContract = SourceContract::Staged;
    fn visit_source_failure_diagnostics(
        source: &mut Self::Error,
        visitor: &mut precision_wire_model::SourceDiagnosticVisitor<'_>,
    ) -> Result<ControlFlow<()>, precision_wire_model::SourceDiagnosticFinalizationError> {
        visit_tagged_failure_diagnostics(source, visitor)
    }
    fn with_source(
        _operation: &ModelOperation<'_, '_, '_, Self::Error>,
        _: SourceNode<'_>,
        _: &mut ModelVisitor<'_>,
    ) -> Result<Projection, Self::Error> {
        panic!("prepared numeric map required")
    }
    fn with_staged_source(
        operation: &ModelOperation<'_, '_, '_, ModelProjectionError<Self::Error>>,
        source: StagedSource<'_>,
        visitor: &mut ModelVisitor<'_>,
    ) -> Result<Projection, ModelProjectionError<Self::Error>> {
        acquire_tagged_source(
            source.node(),
            "$serde_json::private::Number",
            &mut |value| tag_length(operation.context(), value),
            &mut |length, _| visitor(length),
        )
        .map_err(|source| ModelProjectionError::Domain { source })
    }
}

#[test]
fn synthetic_numeric_container_has_capability_without_an_extra_physical_depth() {
    output::<NumericTag>(b"1e0", &4_u64);
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    for depth in [126, 127] {
        let leaf = format!(
            "{{\"kind\":\"x\",\"ordinary\":{}1e0{}}}",
            "[".repeat(depth),
            "]".repeat(depth)
        );
        let document = SourceDocument::parse(leaf.as_bytes(), &memory).unwrap();
        let mut effects = 0;
        let outcome = document.with_model::<Tagged, Infallible>(&mut |_| {
            effects += 1;
            Ok(ControlFlow::Continue(()))
        });
        if depth == 126 {
            assert_eq!(outcome.unwrap(), Projection::Completed);
            assert_eq!(effects, 1);
        } else {
            assert!(matches!(
                outcome.unwrap_err(),
                ModelSourceError::Source {
                    source: SourceError::BufferedDepth {
                        consumed: 128,
                        limit: 128,
                        ..
                    }
                }
            ));
            assert_eq!(effects, 0);
        }
    }
    assert_eq!(memory.retained_bytes(), 0);
}

#[derive(Debug)]
struct ZeroWire;
impl precision_wire_model::WireValue for ZeroWire {
    fn visit_root(&self, _: &mut precision_wire_model::NodeVisitor<'_>) -> ControlFlow<()> {
        ControlFlow::Continue(())
    }
}
#[derive(Debug)]
struct ProtocolBeforeStaging;
impl SourceValue for ProtocolBeforeStaging {
    fn visit_source_root(
        &self,
        _: &mut precision_wire_model::SourceVisitor<'_>,
    ) -> ControlFlow<()> {
        panic!("explicit staged entrance required")
    }
    fn visit_staged_source_root(
        &self,
        _: &mut precision_wire_model::SourceVisitor<'_>,
    ) -> Result<ControlFlow<()>, precision_wire_model::ProjectionError> {
        assert_eq!(
            project(&ZeroWire, &mut |_| panic!("zero producer has no effect")),
            Err(precision_wire_model::ProjectionError::ZeroRoot)
        );
        Err(SourceStagingError::UnavailableRoot.into())
    }
}

#[test]
fn original_protocol_fault_precedes_later_staging_and_staging_causes_remain_walkable() {
    use std::error::Error;
    let account = precision_fixtures::SourceScratchAccount::new(4096);
    let context = precision_wire_model::SourceContext::charged(&account);
    let mut effects = 0;
    assert_eq!(
        precision_wire_model::stage_source(&ProtocolBeforeStaging, &mut |_| {
            effects += 1;
            ControlFlow::Continue(())
        }),
        Err(precision_wire_model::ProjectionError::ZeroRoot)
    );
    assert_eq!(effects, 0);
    let error = project_model_value::<Echo, _>(&context, &Raw, &mut |_| {
        panic!("unavailable preparation has no effect")
    })
    .unwrap_err();
    assert_eq!(
        error.source().unwrap().downcast_ref::<SourceStagingError>(),
        Some(&SourceStagingError::UnavailableRoot),
        "{error:?}, original scratch refusal {:?}",
        account.refusal(),
    );
    output::<Echo>(b"1e0", &"1e+0");
}
