//! Staged tag acquisition preserves actual input order and inherited buffered representation.
#![forbid(unsafe_code)]
#![cfg(test)]
use precision_project_format::{ModelSourceError, SourceDocument, SourceError};
use precision_resource_bounds::ResourceBounds;
use precision_resource_bounds::ScopedMemory;
use precision_wire_model::{
    Buffered, BufferedSource, BufferedSourceModel, ModelOperation, ModelVisitor, Projection,
    SourceModel, SourceNode, SourceValue, TaggedSourceError, WireText, acquire_tagged_source,
    project_source, with_buffered_tagged_source,
};
use std::convert::Infallible;
use std::ops::ControlFlow;

#[derive(Debug, thiserror::Error)]
#[error("invalid tag")]
struct TagError;
fn tag(value: &dyn SourceValue) -> Result<ControlFlow<()>, TagError> {
    let mut valid = false;
    let projected = project_source(value, &mut |node| {
        valid = matches!(node, SourceNode::Text(text) if text.try_equals("ok").unwrap().continue_value().expect("text comparison must complete"));
        ControlFlow::Continue(())
    })
    .map_err(|_| TagError)?;
    if projected == Projection::Stopped {
        return Ok(ControlFlow::Break(()));
    }
    if valid {
        Ok(ControlFlow::Continue(()))
    } else {
        Err(TagError)
    }
}
#[derive(Debug)]
struct Staged;
fn visit_staged_failure_diagnostics(
    source: &mut TaggedSourceError<TagError>,
    visitor: &mut precision_wire_model::SourceDiagnosticVisitor<'_>,
) -> Result<ControlFlow<()>, precision_wire_model::SourceDiagnosticFinalizationError> {
    source.visit_diagnostics(|TagError, _| Ok(ControlFlow::Continue(())), visitor)
}

impl SourceModel for Staged {
    type Error = TaggedSourceError<TagError>;
    fn visit_source_failure_diagnostics(
        source: &mut Self::Error,
        visitor: &mut precision_wire_model::SourceDiagnosticVisitor<'_>,
    ) -> Result<ControlFlow<()>, precision_wire_model::SourceDiagnosticFinalizationError> {
        visit_staged_failure_diagnostics(source, visitor)
    }
    fn with_source(
        _operation: &ModelOperation<'_, '_, '_, Self::Error>,
        source: SourceNode<'_>,
        visitor: &mut ModelVisitor<'_>,
    ) -> Result<Projection, Self::Error> {
        acquire_tagged_source(source, "kind", &mut tag, &mut |(), _| visitor(&0_u8))
    }
}
impl BufferedSourceModel for Staged {
    type Error = TaggedSourceError<TagError>;
    fn visit_buffered_failure_diagnostics(
        source: &mut Self::Error,
        visitor: &mut precision_wire_model::SourceDiagnosticVisitor<'_>,
    ) -> Result<ControlFlow<()>, precision_wire_model::SourceDiagnosticFinalizationError> {
        visit_staged_failure_diagnostics(source, visitor)
    }
    fn with_buffered_source(
        _operation: &ModelOperation<'_, '_, '_, Self::Error>,
        source: BufferedSource<'_>,
        visitor: &mut ModelVisitor<'_>,
    ) -> Result<Projection, Self::Error> {
        with_buffered_tagged_source(source, "kind", &mut tag, &mut |(), _| visitor(&0_u8))
    }
}

#[test]
fn original_tag_and_ordinary_acquisition_stages_precede_payload_delivery() {
    let deep = format!("{}0{}", "[".repeat(127), "]".repeat(127));
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    for (index, bytes) in [
        format!(r#"{{"kind":"bad","ordinary":{deep}}}"#),
        format!(r#"{{"kind":"ok","kind":{deep}}}"#),
    ]
    .into_iter()
    .enumerate()
    {
        let document = SourceDocument::parse(bytes.as_bytes(), &memory).unwrap();
        let mut effects = 0;
        let error = document
            .with_model::<Staged, Infallible>(&mut |_| {
                effects += 1;
                Ok(ControlFlow::Continue(()))
            })
            .unwrap_err();
        if index == 0 {
            assert!(
                matches!(
                    error,
                    ModelSourceError::Domain {
                        source: TaggedSourceError::Tag { source: TagError }
                    }
                ),
                "original tag: {error:?}"
            );
        } else {
            assert!(
                matches!(
                    error,
                    ModelSourceError::Domain {
                        source: TaggedSourceError::Duplicate { name: "kind" }
                    }
                ),
                "duplicate before second value: {error:?}"
            );
        }
        assert_eq!(effects, 0);
    }
    for bytes in [
        format!(r#"{{"ordinary":{deep},"kind":"bad"}}"#),
        format!(r#"{{"ordinary":{deep}}}"#),
    ] {
        let document = SourceDocument::parse(bytes.as_bytes(), &memory).unwrap();
        let mut effects = 0;
        let error = document
            .with_model::<Staged, Infallible>(&mut |_| {
                effects += 1;
                Ok(ControlFlow::Continue(()))
            })
            .unwrap_err();
        assert!(
            matches!(
                error,
                ModelSourceError::Source {
                    source: SourceError::BufferedDepth {
                        consumed: 128,
                        limit: 128,
                        ..
                    }
                }
            ),
            "ordinary acquisition first: {error:?}"
        );
        assert_eq!(effects, 0);
    }
    let bytes = format!(r#"{{"kind":"bad","ordinary":{deep}}}"#);
    let document = SourceDocument::parse(bytes.as_bytes(), &memory).unwrap();
    assert!(matches!(
        document
            .with_model::<Buffered<Staged>, Infallible>(&mut |_| panic!(
                "parent acquisition before model"
            ))
            .unwrap_err(),
        ModelSourceError::Source {
            source: SourceError::BufferedDepth {
                consumed: 128,
                limit: 128,
                ..
            }
        }
    ));
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn filtered_and_tail_plain_children_keep_the_acquired_virtual_number_map() {
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    for bytes in [
        br#"{"kind":"ok","ordinary":1E0}"#.as_slice(),
        br#"["ok",1E0]"#,
    ] {
        let document = SourceDocument::parse(bytes, &memory).unwrap();
        let mut effects = 0;
        assert_eq!(document.project(&mut |_, node| {
            acquire_tagged_source(node, "kind", &mut tag, &mut |(), source| {
                let mut visit = |value: &dyn SourceValue| {
                    project_source(value, &mut |node| {
                        let SourceNode::Object(number) = node else { panic!("virtual numeric map: {node:?}") };
                        number.visit_source_members(&mut |_, text| project_source(text, &mut |node| {
                            assert!(matches!(node, SourceNode::Text(text) if text.try_equals("1e+0").unwrap().continue_value().expect("text comparison must complete"))); effects += 1; ControlFlow::Continue(())
                        }).unwrap().into())
                    }).unwrap().into()
                };
                match source.node() {
                    SourceNode::Object(object) => object.visit_source_members(&mut |key, value| { assert_eq!(key.try_equals("ordinary").unwrap(), ControlFlow::Continue(true)); visit(value) }),
                    SourceNode::Sequence(sequence) => sequence.visit_source_elements(&mut visit),
                    source => panic!("container: {source:?}"),
                }
            }).unwrap().into()
        }).unwrap(), Projection::Completed);
        assert_eq!(effects, 1);
    }
    assert_eq!(memory.retained_bytes(), 0);
}

#[derive(Debug)]
struct Raw;
impl precision_wire_model::SourceProvider for Raw {
    fn visit_source_position(
        &self,
        _: precision_wire_model::SourcePosition,
        _: &mut precision_wire_model::SourceVisitor<'_>,
    ) -> ControlFlow<()> {
        panic!("unavailable provider must not decode tag")
    }
}
impl precision_wire_model::SourceObjectProvider for Raw {
    fn visit_member_positions(
        &self,
        _: &mut dyn FnMut(WireText<'_>, precision_wire_model::SourcePosition) -> ControlFlow<()>,
    ) -> ControlFlow<()> {
        panic!("unavailable provider must not enumerate")
    }
}
#[test]
fn raw_provider_refuses_before_tag_or_consumer_and_missing_is_after_complete_acquisition() {
    let flow = precision_wire_model::source_object_root(&Raw, &mut |source| {
        let error = acquire_tagged_source(source, "kind", &mut tag, &mut |(), _| {
            panic!("unavailable provider has no effects")
        })
        .unwrap_err();
        assert!(matches!(
            error,
            TaggedSourceError::Acquisition {
                source: precision_wire_model::BufferedSourceError::Acquisition(
                    precision_wire_model::BufferedAcquisitionError::UnavailableContainer
                )
            }
        ));
        ControlFlow::Continue(())
    });
    assert!(flow.is_continue());
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let document = SourceDocument::parse(br#"{"ordinary":1E0}"#, &memory).unwrap();
    assert!(matches!(
        document
            .with_model::<Staged, Infallible>(&mut |_| panic!("missing tag"))
            .unwrap_err(),
        ModelSourceError::Domain {
            source: TaggedSourceError::Missing { name: "kind" }
        }
    ));
    let healthy = SourceDocument::parse(br#"{"kind":"ok"}"#, &memory).unwrap();
    assert_eq!(
        healthy
            .with_model::<Staged, Infallible>(&mut |_| Ok(ControlFlow::Continue(())))
            .unwrap(),
        Projection::Completed
    );
}

fn descend(
    source: SourceNode<'_>,
    levels: usize,
    visit: &mut dyn for<'scope> FnMut(SourceNode<'scope>) -> ControlFlow<()>,
) -> ControlFlow<()> {
    if levels == 0 {
        return visit(source);
    }
    let SourceNode::Sequence(sequence) = source else {
        panic!("array wrapper")
    };
    sequence.visit_source_elements(&mut |value| {
        project_source(value, &mut |child| descend(child, levels - 1, visit))
            .map_or(ControlFlow::Break(()), Into::into)
    })
}

#[test]
fn physical_container_entry_refuses_before_tag_conversion_and_unwind_allows_fresh_stage() {
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let bytes = format!(
        "{}{}{}",
        "[".repeat(127),
        r#"{"kind":"bad"}"#,
        "]".repeat(127)
    );
    let document = SourceDocument::parse(bytes.as_bytes(), &memory).unwrap();
    let mut tags = 0;
    let mut effects = 0;
    let error = document
        .project(&mut |_, root| {
            descend(root, 127, &mut |node| {
                let projection = acquire_tagged_source(
                    node,
                    "kind",
                    &mut |_| {
                        tags += 1;
                        Ok::<_, TagError>(ControlFlow::Continue(()))
                    },
                    &mut |(), _| {
                        effects += 1;
                        ControlFlow::Continue(())
                    },
                )
                .unwrap();
                assert_eq!(projection, Projection::Stopped);
                ControlFlow::Break(())
            })
        })
        .unwrap_err();
    assert!(matches!(
        error,
        SourceError::BufferedDepth {
            consumed: 128,
            limit: 128,
            ..
        }
    ));
    assert_eq!(tags, 0);
    assert_eq!(effects, 0);
    let healthy = SourceDocument::parse(br#"{"kind":"ok","ordinary":1E0}"#, &memory).unwrap();
    let caught = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _ = healthy.with_model::<Staged, Infallible>(&mut |_| panic!("staged callback unwind"));
    }));
    assert!(caught.is_err());
    assert_eq!(
        healthy
            .with_model::<Staged, Infallible>(&mut |_| {
                effects += 1;
                Ok(ControlFlow::Continue(()))
            })
            .unwrap(),
        Projection::Completed
    );
    assert_eq!(effects, 1);
    assert_eq!(memory.retained_bytes(), 0);
}
