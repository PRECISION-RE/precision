//! Acquired consumption remains explicit through model fields and scoped replay.
#![forbid(unsafe_code)]
#![cfg(test)]

use precision_fixtures::model_projection::project_buffered_model_source;
use precision_project_format::SourceDocument;
use precision_resource_bounds::ResourceBounds;
use precision_resource_bounds::ScopedMemory;
use precision_wire_model::{
    Buffered, BufferedConsumption, BufferedSource, BufferedSourceModel, ModelVisitor, Projection,
    SourceNode, acquire_owned_source, acquire_source, project_model_value, reference_source,
};
use precision_wire_model_derive::WireSource;
use serde::{Deserialize, Serialize};
use std::convert::Infallible;
use std::ops::ControlFlow;

#[path = "support/source_reference.rs"]
mod source_reference;
use source_reference::Reference;

#[derive(Debug, Serialize, Deserialize, WireSource)]
#[wire_source(error = FieldsError, buffered_error = BufferedFieldsError)]
struct Fields {
    values: Vec<()>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    optional: Option<()>,
}

#[derive(Debug, Serialize, Deserialize, WireSource)]
#[wire_source(error = InternalError, buffered_error = BufferedInternalError)]
#[serde(tag = "kind")]
enum Internal {
    Payload { fields: Fields },
}

#[test]
fn internal_tag_diagnostic_traversal_preserves_the_integer_cause() {
    use precision_wire_model::{
        ScalarSourceError, SourceModel, SourceShape, SourceShapeError, TaggedSourceError,
    };

    let mut source = InternalError::Tag(TaggedSourceError::Tag {
        source: InternalErrorIdentifier::Integer(ScalarSourceError::Shape(
            SourceShapeError::Mismatch {
                expected: SourceShape::Number,
                found: SourceShape::Null,
            },
        )),
    });
    let mut visitor = |_| panic!("integer shape failure owns no diagnostic custody");
    assert!(
        Internal::visit_source_failure_diagnostics(&mut source, &mut visitor)
            .unwrap()
            .is_continue()
    );
    assert!(matches!(
        source,
        InternalError::Tag(TaggedSourceError::Tag {
            source: InternalErrorIdentifier::Integer(ScalarSourceError::Shape(_))
        })
    ));
}

#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum OwnedRefOracle {
    Internal(Internal),
}

fn assert_unit_shape(
    error: &(dyn std::error::Error + 'static),
    found: precision_wire_model::SourceShape,
) {
    let mut current = Some(error);
    while let Some(source) = current {
        if let Some(shape) = source.downcast_ref::<precision_wire_model::SourceShapeError>() {
            assert_eq!(
                shape,
                &precision_wire_model::SourceShapeError::Mismatch {
                    expected: precision_wire_model::SourceShape::Null,
                    found,
                }
            );
            return;
        }
        current = source.source();
    }
    panic!("original unit shape cause missing: {error}");
}

#[test]
fn primitive_unit_consumption_distinguishes_empty_map_from_null_without_effects_on_refusal() {
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    for (bytes, owned, referenced, shape) in [
        (
            b"null".as_slice(),
            true,
            true,
            precision_wire_model::SourceShape::Null,
        ),
        (
            b"{}".as_slice(),
            true,
            false,
            precision_wire_model::SourceShape::Object,
        ),
        (
            b"[]".as_slice(),
            false,
            false,
            precision_wire_model::SourceShape::Sequence,
        ),
        (
            b"{\"value\":null}".as_slice(),
            false,
            false,
            precision_wire_model::SourceShape::Object,
        ),
        (
            b"0".as_slice(),
            false,
            false,
            precision_wire_model::SourceShape::Number,
        ),
    ] {
        let document = SourceDocument::parse(bytes, &memory).unwrap();
        let mut owned_effects = 0;
        let owned_result = document.with_model::<Buffered<()>, Infallible>(&mut |_| {
            owned_effects += 1;
            Ok(ControlFlow::Continue(()))
        });
        assert_eq!(owned_result.is_ok(), owned, "{bytes:?}: {owned_result:?}");
        assert_eq!(owned_effects, usize::from(owned));
        if let Err(error) = &owned_result {
            assert_unit_shape(error, shape);
        }
        let mut referenced_effects = 0;
        let referenced_result = document.with_model::<Reference<()>, Infallible>(&mut |_| {
            referenced_effects += 1;
            Ok(ControlFlow::Continue(()))
        });
        assert_eq!(
            referenced_result.is_ok(),
            referenced,
            "{bytes:?}: {referenced_result:?}"
        );
        assert_eq!(referenced_effects, usize::from(referenced));
        if let Err(error) = &referenced_result {
            assert_unit_shape(error, shape);
        }
        let mut direct_effects = 0;
        let direct = document.with_model::<(), Infallible>(&mut |_| {
            direct_effects += 1;
            Ok(ControlFlow::Continue(()))
        });
        let owned_direct = serde_json::from_slice::<()>(bytes);
        assert_eq!(
            direct.is_ok(),
            owned_direct.is_ok(),
            "{bytes:?}: {owned_direct:?}"
        );
        assert_eq!(
            direct.is_ok(),
            shape == precision_wire_model::SourceShape::Null
        );
        assert_eq!(
            direct_effects,
            usize::from(shape == precision_wire_model::SourceShape::Null)
        );
        if let Err(error) = &direct {
            assert_unit_shape(error, shape);
        }
        assert_eq!(memory.retained_bytes(), 0);
    }
}

#[test]
fn generated_fields_and_collection_elements_inherit_reference_consumption() {
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    for bytes in [
        br#"{"values":[{}]}"#.as_slice(),
        br#"{"values":[],"optional":{}}"#.as_slice(),
    ] {
        let document = SourceDocument::parse(bytes, &memory).unwrap();
        let mut owned_effects = 0;
        assert_eq!(
            document
                .with_model::<Buffered<Fields>, Infallible>(&mut |_| {
                    owned_effects += 1;
                    Ok(ControlFlow::Continue(()))
                })
                .unwrap(),
            Projection::Completed
        );
        assert_eq!(owned_effects, 1);
        let mut reference_effects = 0;
        assert!(
            document
                .with_model::<Reference<Fields>, Infallible>(&mut |_| {
                    reference_effects += 1;
                    Ok(ControlFlow::Continue(()))
                })
                .is_err()
        );
        assert_eq!(reference_effects, 0);
    }
    let document = SourceDocument::parse(br#"{"values":[null]}"#, &memory).unwrap();
    assert_eq!(
        document
            .with_model::<Reference<Fields>, Infallible>(&mut |_| Ok(ControlFlow::Continue(())))
            .unwrap(),
        Projection::Completed
    );
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn explicit_owned_reacquisition_and_internal_conversion_do_not_reset_to_direct() {
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let document = SourceDocument::parse(b"[[{}]]", &memory).unwrap();
    let mut effects = 0;
    assert_eq!(
        document
            .project(&mut |context, root| {
                let SourceNode::Sequence(outer) = root else {
                    panic!("outer sequence");
                };
                outer.visit_element_occurrences(&mut |value| {
                    acquire_source(&value, &mut |owned| {
                        assert_eq!(owned.consumption(), BufferedConsumption::Owned);
                        reference_source(owned, &mut |referenced| {
                            let SourceNode::Sequence(sequence) = referenced.node() else {
                                panic!("sequence");
                            };
                            sequence.visit_element_occurrences(&mut |occurrence| {
                                assert_eq!(
                                    precision_wire_model::SourceValue::buffered_consumption(
                                        &occurrence
                                    ),
                                    BufferedConsumption::Referenced
                                );
                                assert!(
                                    project_model_value::<Buffered<()>, _>(
                                        context,
                                        &occurrence,
                                        &mut |_| panic!("referenced empty map refuses")
                                    )
                                    .is_err()
                                );
                                acquire_owned_source(&occurrence, &mut |reacquired| {
                                    assert_eq!(
                                        reacquired.consumption(),
                                        BufferedConsumption::Owned
                                    );
                                    project_buffered_model_source::<()>(
                                        context,
                                        reacquired,
                                        &mut |_| {
                                            effects += 1;
                                            ControlFlow::Continue(())
                                        },
                                    )
                                    .unwrap()
                                    .into()
                                })
                                .unwrap()
                                .into()
                            })
                        })
                        .unwrap()
                        .into()
                    })
                    .unwrap()
                    .into()
                })
            })
            .unwrap(),
        Projection::Completed
    );
    assert_eq!(effects, 1);

    let bytes = br#"{"kind":"Payload","fields":{"values":[{}]}}"#;
    let oracle: OwnedRefOracle = serde_json::from_slice(bytes).unwrap();
    let OwnedRefOracle::Internal(Internal::Payload { fields }) = oracle;
    assert_eq!(fields.values.len(), 1);
    let document = SourceDocument::parse(bytes, &memory).unwrap();
    assert_eq!(
        document
            .with_model::<Reference<Internal>, Infallible>(&mut |_| Ok(ControlFlow::Continue(())))
            .unwrap(),
        Projection::Completed
    );
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn referenced_scopes_keep_stop_unwind_and_fresh_reuse() {
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let document = SourceDocument::parse(b"[null]", &memory).unwrap();
    let mut effects = 0;
    assert_eq!(
        document
            .with_model::<Reference<Vec<()>>, Infallible>(&mut |_| {
                effects += 1;
                Ok(ControlFlow::Break(()))
            })
            .unwrap(),
        Projection::Stopped
    );
    assert_eq!(effects, 1);
    let unwind = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _ = document.with_model::<Reference<Vec<()>>, Infallible>(&mut |_| {
            panic!("reference visitor unwind")
        });
    }));
    assert!(unwind.is_err());
    assert_eq!(memory.retained_bytes(), 0);
    assert_eq!(
        document
            .with_model::<Reference<Vec<()>>, Infallible>(&mut |_| Ok(ControlFlow::Continue(())))
            .unwrap(),
        Projection::Completed
    );
}

#[derive(Debug)]
struct ScopeProbe;

impl BufferedSourceModel for ScopeProbe {
    type Error = precision_wire_model::BufferedSourceError;

    fn visit_buffered_failure_diagnostics(
        source: &mut Self::Error,
        visitor: &mut precision_wire_model::SourceDiagnosticVisitor<'_>,
    ) -> Result<ControlFlow<()>, precision_wire_model::SourceDiagnosticFinalizationError> {
        source.visit_diagnostics(visitor)
    }

    fn with_buffered_source(
        operation: &::precision_wire_model::ModelOperation<'_, '_, '_, Self::Error>,
        source: BufferedSource<'_>,
        visitor: &mut ModelVisitor<'_>,
    ) -> Result<Projection, Self::Error> {
        reference_source(source, &mut |reference| {
            let mut inspect = |occurrence: precision_wire_model::SourceOccurrence<'_>| {
                assert_eq!(
                    precision_wire_model::SourceValue::buffered_consumption(&occurrence),
                    BufferedConsumption::Referenced
                );
                let mut refused_effects = 0;
                assert!(
                    project_model_value::<Buffered<()>, _>(
                        operation.context(),
                        &occurrence,
                        &mut |_| {
                            refused_effects += 1;
                            ControlFlow::Continue(())
                        }
                    )
                    .is_err()
                );
                assert_eq!(refused_effects, 0);
                let mut owned_effects = 0;
                assert_eq!(
                    acquire_owned_source(&occurrence, &mut |owned| {
                        assert_eq!(owned.consumption(), BufferedConsumption::Owned);
                        project_buffered_model_source::<()>(operation.context(), owned, &mut |_| {
                            owned_effects += 1;
                            ControlFlow::Continue(())
                        })
                        .unwrap()
                        .into()
                    })
                    .unwrap(),
                    Projection::Completed
                );
                assert_eq!(owned_effects, 1);
                ControlFlow::Continue(())
            };
            match reference.node() {
                SourceNode::Object(object) => {
                    object.visit_source_without_member("skip", &mut |node| {
                        let SourceNode::Object(filtered) = node else {
                            panic!("filtered object");
                        };
                        filtered.visit_member_occurrences(&mut |name, occurrence| {
                            assert_eq!(
                                name.try_equals("value").unwrap(),
                                std::ops::ControlFlow::Continue(true)
                            );
                            inspect(occurrence)
                        })
                    })
                }
                SourceNode::Sequence(sequence) => sequence.visit_source_tail(&mut |node| {
                    let SourceNode::Sequence(tail) = node else {
                        panic!("sequence tail");
                    };
                    tail.visit_element_occurrences(&mut inspect)
                }),
                _ => panic!("scoped container"),
            }
        })?;
        Ok(visitor(&()).into())
    }
}

#[test]
fn filtered_objects_and_sequence_tails_preserve_referenced_replay() {
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    for bytes in [
        br#"{"skip":null,"value":{}}"#.as_slice(),
        b"[null,{}]".as_slice(),
    ] {
        let document = SourceDocument::parse(bytes, &memory).unwrap();
        let mut effects = 0;
        assert_eq!(
            document
                .with_model::<Buffered<ScopeProbe>, Infallible>(&mut |_| {
                    effects += 1;
                    Ok(ControlFlow::Continue(()))
                })
                .unwrap(),
            Projection::Completed
        );
        assert_eq!(effects, 1);
        assert_eq!(memory.retained_bytes(), 0);
    }
}
