use precision_wire_model::{
    BufferedSource, BufferedSourceConstruction, BufferedSourceModel, ModelOperation, ModelVisitor,
    Projection, SourceConstruction, SourceModel, SourceNode,
};
use std::ops::ControlFlow;

use super::InstructionLength;
use super::instruction_length_error::InstructionLengthError;

/// Failure constructing an instruction length from its source.
#[derive(Debug, thiserror::Error)]
pub enum InstructionLengthSourceError {
    /// The source is not a byte count.
    #[error("instruction length source is not a byte count")]
    Bytes(#[source] <u8 as SourceModel>::Error),
    /// The byte count is outside the instruction length domain.
    #[error("instruction length source is outside the instruction length domain")]
    Length(#[from] InstructionLengthError),
}

impl SourceModel for InstructionLength {
    type Error = InstructionLengthSourceError;

    fn classify_source_failure(source: &Self::Error) -> precision_wire_model::SourceFailureClass {
        match source {
            InstructionLengthSourceError::Bytes(source) => {
                <u8 as SourceModel>::classify_source_failure(source)
            }
            InstructionLengthSourceError::Length(_) => {
                precision_wire_model::SourceFailureClass::SemanticRejection
            }
        }
    }

    fn visit_source_failure_diagnostics(
        source: &mut Self::Error,
        visitor: &mut precision_wire_model::SourceDiagnosticVisitor<'_>,
    ) -> Result<ControlFlow<()>, precision_wire_model::SourceDiagnosticFinalizationError> {
        match source {
            InstructionLengthSourceError::Bytes(source) => {
                <u8 as SourceModel>::visit_source_failure_diagnostics(source, visitor)
            }
            InstructionLengthSourceError::Length(_) => Ok(ControlFlow::Continue(())),
        }
    }

    fn with_source(
        operation: &ModelOperation<'_, '_, '_, InstructionLengthSourceError>,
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

impl SourceConstruction for InstructionLength {
    type Value = Self;

    fn construct_direct(
        operation: &ModelOperation<'_, '_, '_, InstructionLengthSourceError>,
        source: SourceNode<'_>,
    ) -> Result<ControlFlow<(), Self>, Self::Error> {
        // TODO: Admit child mapping and result carriers before constructing them.
        let ControlFlow::Continue(bytes) = operation
            .with_child(InstructionLengthSourceError::Bytes, |child| {
                <u8 as SourceConstruction>::construct_direct(child, source)
            })?
        else {
            return Ok(ControlFlow::Break(()));
        };
        match Self::try_from(bytes) {
            Ok(value) => Ok(ControlFlow::Continue(value)),
            Err(source) => operation
                .fail(InstructionLengthSourceError::Length(source))
                .map(|_| ControlFlow::Break(())),
        }
    }
}

impl BufferedSourceModel for InstructionLength {
    type Error = InstructionLengthSourceError;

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
        operation: &ModelOperation<'_, '_, '_, InstructionLengthSourceError>,
        source: BufferedSource<'_>,
        visitor: &mut ModelVisitor<'_>,
    ) -> Result<Projection, Self::Error> {
        <Self as SourceModel>::with_source(operation, source.node(), visitor)
    }
}

impl BufferedSourceConstruction for InstructionLength {
    type Value = Self;

    fn construct_buffered(
        operation: &ModelOperation<'_, '_, '_, InstructionLengthSourceError>,
        source: BufferedSource<'_>,
    ) -> Result<ControlFlow<(), Self>, Self::Error> {
        <Self as SourceConstruction>::construct_direct(operation, source.node())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use precision_wire_model::{ScalarSourceError, SourceShape, SourceShapeError};

    #[test]
    fn diagnostic_traversal_preserves_the_original_byte_failure() {
        let mut source = InstructionLengthSourceError::Bytes(ScalarSourceError::Shape(
            SourceShapeError::Mismatch {
                expected: SourceShape::Number,
                found: SourceShape::Null,
            },
        ));
        let mut visitor = |_| panic!("scalar shape failure owns no diagnostic custody");
        assert!(
            InstructionLength::visit_source_failure_diagnostics(&mut source, &mut visitor)
                .unwrap()
                .is_continue()
        );
        assert!(matches!(
            source,
            InstructionLengthSourceError::Bytes(ScalarSourceError::Shape(_))
        ));
    }

    #[test]
    fn classification_keeps_domain_and_protocol_failures_distinct() {
        use precision_wire_model::{ProjectionError, ScalarSourceError, SourceFailureClass};

        let domain = InstructionLengthSourceError::Length(InstructionLengthError { bytes: 0 });
        let protocol = InstructionLengthSourceError::Bytes(ScalarSourceError::Projection(
            ProjectionError::ZeroRoot,
        ));
        assert_eq!(
            InstructionLength::classify_source_failure(&domain),
            SourceFailureClass::SemanticRejection
        );
        assert_eq!(
            InstructionLength::classify_source_failure(&protocol),
            SourceFailureClass::Operational
        );
    }

    #[test]
    fn construction_preserves_the_original_length_refusal_and_prior_stop() {
        let context = precision_wire_model::SourceContext::refusing();
        let operation = ModelOperation::raw(&context);
        assert!(matches!(
            InstructionLength::construct_direct(&operation, SourceNode::Number("0")),
            Err(InstructionLengthSourceError::Length(
                InstructionLengthError { bytes: 0 }
            ))
        ));
        let stopped = precision_wire_model::with_typed_failure_scope(|capture| {
            assert_eq!(capture.capture(), Ok(true));
            assert!(matches!(
                InstructionLength::with_source(
                    &operation,
                    SourceNode::Number("1"),
                    &mut |_| panic!("prior stop reached visitor")
                ),
                Ok(Projection::Stopped)
            ));
            Err::<(), _>(std::io::Error::from(std::io::ErrorKind::Interrupted))
        });
        assert!(
            matches!(stopped, Err(precision_wire_model::TypedFailureBoundaryError::Operation(source)) if source.kind() == std::io::ErrorKind::Interrupted)
        );
    }
}
