use super::{
    ModelVisitor, ScalarSourceError, SourceConstruction, SourceModel, SourceNode, SourceShape,
    SourceShapeError,
};
use crate::Projection;
use std::ops::ControlFlow;

impl SourceModel for bool {
    type Error = ScalarSourceError;

    fn classify_source_failure(source: &Self::Error) -> crate::SourceFailureClass {
        source.classify()
    }

    fn visit_source_failure_diagnostics(
        source: &mut Self::Error,
        visitor: &mut crate::SourceDiagnosticVisitor<'_>,
    ) -> Result<ControlFlow<()>, crate::SourceDiagnosticFinalizationError> {
        source.visit_diagnostics(visitor)
    }

    fn with_source(
        operation: &crate::ModelOperation<'_, '_, '_, Self::Error>,
        source: SourceNode<'_>,
        visitor: &mut ModelVisitor<'_>,
    ) -> Result<Projection, Self::Error> {
        let ControlFlow::Continue(value) =
            <Self as SourceConstruction>::construct_direct(operation, source)?
        else {
            return Ok(Projection::Stopped);
        };
        let outcome = visitor(&value);
        if crate::projection_checkpoint()?.is_break() {
            return Ok(Projection::Stopped);
        }
        Ok(outcome.into())
    }
}

impl SourceConstruction for bool {
    type Value = Self;

    fn construct_direct(
        _operation: &crate::ModelOperation<'_, '_, '_, Self::Error>,
        source: SourceNode<'_>,
    ) -> Result<ControlFlow<(), Self>, Self::Error> {
        if crate::projection_checkpoint()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let SourceNode::Boolean(value) = source else {
            return Err(SourceShapeError::Mismatch {
                expected: SourceShape::Boolean,
                found: source.shape(),
            }
            .into());
        };
        Ok(ControlFlow::Continue(value))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scalar_failure_inspection_distinguishes_shape_and_protocol() {
        let shape = ScalarSourceError::Shape(SourceShapeError::Mismatch {
            expected: SourceShape::Boolean,
            found: SourceShape::Null,
        });
        assert_eq!(
            bool::classify_source_failure(&shape),
            crate::SourceFailureClass::SemanticRejection
        );
        let protocol = ScalarSourceError::Projection(crate::ProjectionError::WorkspaceSizeOverflow);
        assert_eq!(
            bool::classify_source_failure(&protocol),
            crate::SourceFailureClass::Operational
        );
    }

    #[test]
    fn prior_typed_stop_precedes_boolean_shape_validation() {
        let context = crate::SourceContext::refusing();
        let outcome = crate::with_typed_failure_scope(|capture| {
            assert_eq!(capture.capture(), Ok(true));
            assert!(matches!(
                bool::construct_direct(&crate::ModelOperation::raw(&context), SourceNode::Null),
                Ok(ControlFlow::Break(()))
            ));
            Err::<(), _>(std::io::Error::from(std::io::ErrorKind::Interrupted))
        });
        assert!(
            matches!(outcome, Err(crate::TypedFailureBoundaryError::Operation(source)) if source.kind() == std::io::ErrorKind::Interrupted)
        );
    }

    #[test]
    fn scalar_visitors_cannot_hide_a_typed_stop_as_completion() {
        let context = crate::SourceContext::refusing();
        let operation = crate::ModelOperation::raw(&context);
        for number in [false, true] {
            let outcome = crate::with_typed_failure_scope(|capture| {
                let mut visitor = |_: &dyn crate::WireValue| {
                    assert_eq!(capture.capture(), Ok(true));
                    ControlFlow::Continue(())
                };
                let projected = if number {
                    u8::with_source(&operation, SourceNode::Number("1"), &mut visitor)
                } else {
                    bool::with_source(&operation, SourceNode::Boolean(true), &mut visitor)
                };
                assert!(matches!(projected, Ok(Projection::Stopped)));
                Err::<(), _>(std::io::Error::from(std::io::ErrorKind::Interrupted))
            });
            assert!(
                matches!(outcome, Err(crate::TypedFailureBoundaryError::Operation(source)) if source.kind() == std::io::ErrorKind::Interrupted)
            );
        }
    }
}
