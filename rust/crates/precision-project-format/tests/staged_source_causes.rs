//! Staged acquisition keeps its typed first cause through normalized emission.
#![forbid(unsafe_code)]
#![cfg(test)]
use std::cell::Cell;
use std::ops::ControlFlow;

use precision_project_format::{
    CountSink, EmissionMode, ModelSourceError, SourceDocument, SourceError, emit_scoped,
};
use precision_resource_bounds::ResourceBounds;
use precision_resource_bounds::ScopedMemory;
use precision_wire_model::{
    BufferedAcquisitionError, BufferedSource, BufferedSourceError, ModelVisitor, NodeVisitor,
    Projection, SourceModel, SourceNode, SourceObjectProvider, SourcePosition, SourceProvider,
    SourceValue, SourceVisitor, TaggedSourceError, WireNode, WireText, WireValue,
    acquire_tagged_source, project_source, source_object_root,
};

#[derive(Debug, thiserror::Error)]
#[error("invalid fixture tag")]
struct TagError;

#[derive(Debug, Default)]
struct LateProvider(Cell<usize>);
impl SourceProvider for LateProvider {
    fn check_buffered_container(&self) -> Result<ControlFlow<()>, BufferedSourceError> {
        Ok(ControlFlow::Continue(()))
    }
    fn visit_source_position(
        &self,
        _: SourcePosition,
        visitor: &mut SourceVisitor<'_>,
    ) -> ControlFlow<()> {
        visitor(SourceNode::Text(WireText::Utf8("ok")))
    }
    fn visit_buffered_source_position(
        &self,
        position: SourcePosition,
        visitor: &mut SourceVisitor<'_>,
    ) -> Result<ControlFlow<()>, BufferedSourceError> {
        let call = self.0.get();
        self.0.set(call + 1);
        if call == 0 {
            Ok(visitor(SourceNode::Number("7")))
        } else {
            Err(BufferedAcquisitionError::AcquisitionStopped { position }.into())
        }
    }
}
impl SourceObjectProvider for LateProvider {
    fn visit_member_positions(
        &self,
        visitor: &mut dyn FnMut(WireText<'_>, SourcePosition) -> ControlFlow<()>,
    ) -> ControlFlow<()> {
        visitor(WireText::Utf8("kind"), SourcePosition::new(0))?;
        visitor(WireText::Utf8("ordinary"), SourcePosition::new(1))
    }
}

#[derive(Debug)]
struct SourceWire<'scope>(BufferedSource<'scope>);
impl WireValue for SourceWire<'_> {
    fn visit_root(&self, visitor: &mut NodeVisitor<'_>) -> ControlFlow<()> {
        let SourceNode::Object(object) = self.0.node() else {
            panic!("object fixture")
        };
        object.visit_source_members(&mut |_, value| match project_source(value, &mut |_| {
            ControlFlow::Continue(())
        }) {
            Ok(projected) => projected.into(),
            Err(_) => ControlFlow::Break(()),
        })?;
        visitor(WireNode::Null)
    }
}

fn late_view(visitor: &mut ModelVisitor<'_>) -> Result<Projection, TaggedSourceError<TagError>> {
    let provider = LateProvider::default();
    let mut failure = None;
    let projected = source_object_root(&provider, &mut |node| match acquire_tagged_source(
        node,
        "kind",
        &mut |value: &dyn SourceValue| {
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
        },
        &mut |(), source| visitor(&SourceWire(source)),
    ) {
        Ok(flow) => flow.into(),
        Err(error) => {
            failure = Some(error);
            ControlFlow::Break(())
        }
    });
    match failure {
        Some(error) => Err(error),
        None => Ok(projected.into()),
    }
}

#[derive(Debug)]
struct LateModel;
fn visit_tag_failure_diagnostics(
    source: &mut TaggedSourceError<TagError>,
    visitor: &mut precision_wire_model::SourceDiagnosticVisitor<'_>,
) -> Result<ControlFlow<()>, precision_wire_model::SourceDiagnosticFinalizationError> {
    source.visit_diagnostics(|TagError, _| Ok(ControlFlow::Continue(())), visitor)
}

impl SourceModel for LateModel {
    type Error = TaggedSourceError<TagError>;
    fn visit_source_failure_diagnostics(
        source: &mut Self::Error,
        visitor: &mut precision_wire_model::SourceDiagnosticVisitor<'_>,
    ) -> Result<ControlFlow<()>, precision_wire_model::SourceDiagnosticFinalizationError> {
        visit_tag_failure_diagnostics(source, visitor)
    }
    fn with_source(
        _operation: &::precision_wire_model::ModelOperation<'_, '_, '_, Self::Error>,
        _: SourceNode<'_>,
        visitor: &mut ModelVisitor<'_>,
    ) -> Result<Projection, Self::Error> {
        late_view(visitor)
    }
}

#[test]
fn acquisition_before_emitter_error_keeps_original_source_and_zero_output() {
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let document = SourceDocument::parse(b"null", &memory).unwrap();
    for mode in [EmissionMode::Record, EmissionMode::Identity] {
        let mut sink = CountSink::default();
        let mut calls = 0;
        let error = document
            .with_model::<LateModel, precision_project_format::EmissionError>(&mut |value| {
                calls += 1;
                emit_scoped(value, mode, &mut sink)?;
                Ok(ControlFlow::Continue(()))
            })
            .unwrap_err();
        assert!(
            matches!(error, ModelSourceError::Source { source: SourceError::Acquisition { source: BufferedSourceError::Acquisition(BufferedAcquisitionError::AcquisitionStopped { position }) } } if position == SourcePosition::new(1)),
            "original acquisition cause: {error:?}"
        );
        assert_eq!(calls, 1);
        assert_eq!(sink.count(), 0);
    }
}

#[derive(Debug)]
struct CallerThenLate;
impl SourceModel for CallerThenLate {
    type Error = TaggedSourceError<TagError>;
    fn visit_source_failure_diagnostics(
        source: &mut Self::Error,
        visitor: &mut precision_wire_model::SourceDiagnosticVisitor<'_>,
    ) -> Result<ControlFlow<()>, precision_wire_model::SourceDiagnosticFinalizationError> {
        visit_tag_failure_diagnostics(source, visitor)
    }
    fn with_source(
        _operation: &::precision_wire_model::ModelOperation<'_, '_, '_, Self::Error>,
        _: SourceNode<'_>,
        visitor: &mut ModelVisitor<'_>,
    ) -> Result<Projection, Self::Error> {
        let _ = visitor(&7_u8);
        let _ = late_view(&mut |value| {
            let _ = precision_wire_model::project(value, &mut |_| ControlFlow::Continue(()));
            ControlFlow::Break(())
        });
        Ok(Projection::Stopped)
    }
}

#[test]
fn genuine_caller_failure_precedes_later_acquisition_and_fresh_reuse() {
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let document = SourceDocument::parse(b"null", &memory).unwrap();
    let mut calls = 0;
    let error = document
        .with_model::<CallerThenLate, std::io::Error>(&mut |_| {
            calls += 1;
            Err(std::io::Error::new(
                std::io::ErrorKind::UnexpectedEof,
                String::from_utf8(vec![0xff]).unwrap_err(),
            ))
        })
        .unwrap_err();
    let ModelSourceError::Visitor { source } = error else {
        panic!("original caller: {error:?}")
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
    assert_eq!(calls, 1);
    let healthy = SourceDocument::parse(b"7", &memory).unwrap();
    assert_eq!(
        healthy
            .with_model::<u8, std::convert::Infallible>(&mut |_| Ok(ControlFlow::Continue(())))
            .unwrap(),
        Projection::Completed
    );
    assert_eq!(memory.retained_bytes(), 0);
}
