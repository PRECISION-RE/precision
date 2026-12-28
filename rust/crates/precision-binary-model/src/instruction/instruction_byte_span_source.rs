use precision_wire_model::{
    BufferedSource, BufferedSourceConstruction, BufferedSourceModel, ModelOperation, ModelVisitor,
    Projection, SourceConstruction, SourceModel, SourceNode,
};
use std::ops::ControlFlow;

use super::instruction_byte_span::SpanRecord;
use super::{InstructionByteSpan, InstructionEncodingError};

/// Failure constructing an encoded field from its source.
#[derive(Debug, thiserror::Error)]
pub enum InstructionByteSpanSourceError {
    /// The source is not a complete encoded-field record.
    #[error("encoded field source is not a valid record")]
    Record(#[source] <SpanRecord as SourceModel>::Error),
    /// The record is outside the encoded-field domain of the instruction.
    #[error("encoded field source is outside the instruction")]
    Span(#[from] InstructionEncodingError),
}

impl SourceModel for InstructionByteSpan {
    type Error = InstructionByteSpanSourceError;

    fn classify_source_failure(source: &Self::Error) -> precision_wire_model::SourceFailureClass {
        match source {
            InstructionByteSpanSourceError::Record(source) => {
                <SpanRecord as SourceModel>::classify_source_failure(source)
            }
            InstructionByteSpanSourceError::Span(_) => {
                precision_wire_model::SourceFailureClass::SemanticRejection
            }
        }
    }

    fn visit_source_failure_diagnostics(
        source: &mut Self::Error,
        visitor: &mut precision_wire_model::SourceDiagnosticVisitor<'_>,
    ) -> Result<ControlFlow<()>, precision_wire_model::SourceDiagnosticFinalizationError> {
        match source {
            InstructionByteSpanSourceError::Record(source) => {
                <SpanRecord as SourceModel>::visit_source_failure_diagnostics(source, visitor)
            }
            InstructionByteSpanSourceError::Span(_) => Ok(ControlFlow::Continue(())),
        }
    }

    fn with_source(
        operation: &ModelOperation<'_, '_, '_, InstructionByteSpanSourceError>,
        source: SourceNode<'_>,
        visitor: &mut ModelVisitor<'_>,
    ) -> Result<Projection, Self::Error> {
        let ControlFlow::Continue(value) =
            <Self as SourceConstruction>::construct_direct(operation, source)?
        else {
            return Ok(Projection::Stopped);
        };
        let outcome = visitor(&value);
        if !matches!(
            precision_wire_model::projection_checkpoint(),
            Ok(ControlFlow::Continue(()))
        ) {
            return Ok(Projection::Stopped);
        }
        Ok(outcome.into())
    }
}

impl SourceConstruction for InstructionByteSpan {
    type Value = Self;

    fn construct_direct(
        operation: &ModelOperation<'_, '_, '_, InstructionByteSpanSourceError>,
        source: SourceNode<'_>,
    ) -> Result<ControlFlow<(), Self>, Self::Error> {
        // TODO: Admit child mapping and result carriers before constructing them.
        let ControlFlow::Continue(record) = operation
            .with_child(InstructionByteSpanSourceError::Record, |child| {
                <SpanRecord as SourceConstruction>::construct_direct(child, source)
            })?
        else {
            return Ok(ControlFlow::Break(()));
        };
        match Self::try_from(record) {
            Ok(value) => Ok(ControlFlow::Continue(value)),
            Err(source) => operation
                .fail(InstructionByteSpanSourceError::Span(source))
                .map(|_| ControlFlow::Break(())),
        }
    }
}

impl BufferedSourceModel for InstructionByteSpan {
    type Error = InstructionByteSpanSourceError;

    fn classify_buffered_failure(source: &Self::Error) -> precision_wire_model::SourceFailureClass {
        <Self as SourceModel>::classify_source_failure(source)
    }

    fn visit_buffered_failure_diagnostics(
        source: &mut Self::Error,
        visitor: &mut precision_wire_model::SourceDiagnosticVisitor<'_>,
    ) -> Result<ControlFlow<()>, precision_wire_model::SourceDiagnosticFinalizationError> {
        <Self as SourceModel>::visit_source_failure_diagnostics(source, visitor)
    }

    fn with_buffered_source(
        operation: &ModelOperation<'_, '_, '_, InstructionByteSpanSourceError>,
        source: BufferedSource<'_>,
        visitor: &mut ModelVisitor<'_>,
    ) -> Result<Projection, Self::Error> {
        <Self as SourceModel>::with_source(operation, source.node(), visitor)
    }
}

impl BufferedSourceConstruction for InstructionByteSpan {
    type Value = Self;

    fn construct_buffered(
        operation: &ModelOperation<'_, '_, '_, InstructionByteSpanSourceError>,
        source: BufferedSource<'_>,
    ) -> Result<ControlFlow<(), Self>, Self::Error> {
        <Self as SourceConstruction>::construct_direct(operation, source.node())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn invalid_span_is_a_semantic_rejection() {
        let source = InstructionByteSpanSourceError::Span(InstructionEncodingError::Empty {
            offset: crate::ByteCount::new(0),
        });
        assert_eq!(
            InstructionByteSpan::classify_source_failure(&source),
            precision_wire_model::SourceFailureClass::SemanticRejection,
        );
    }
}
