use crate::{
    BufferedConsumption, BufferedSource, BufferedSourceModel, ModelProjectionError, ModelVisitor,
    Projection, ProjectionVisitError, SourceModel, SourceNode, SourceShape, SourceShapeError,
    try_visit_source_members,
};
use std::ops::ControlFlow;

impl SourceModel for () {
    type Error = SourceShapeError;

    fn classify_source_failure(_: &Self::Error) -> crate::SourceFailureClass {
        crate::SourceFailureClass::SemanticRejection
    }

    fn visit_source_failure_diagnostics(
        _: &mut Self::Error,
        _: &mut crate::SourceDiagnosticVisitor<'_>,
    ) -> Result<std::ops::ControlFlow<()>, crate::SourceDiagnosticFinalizationError> {
        Ok(std::ops::ControlFlow::Continue(()))
    }

    fn with_source(
        _operation: &crate::ModelOperation<'_, '_, '_, Self::Error>,
        source: SourceNode<'_>,
        visitor: &mut ModelVisitor<'_>,
    ) -> Result<Projection, Self::Error> {
        if !matches!(source, SourceNode::Null) {
            return Err(SourceShapeError::Mismatch {
                expected: SourceShape::Null,
                found: source.shape(),
            });
        }
        Ok(visitor(&()).into())
    }
}

impl BufferedSourceModel for () {
    type Error = ModelProjectionError<SourceShapeError>;

    fn classify_buffered_failure(source: &Self::Error) -> crate::SourceFailureClass {
        source.classify(<Self as SourceModel>::classify_source_failure)
    }

    fn visit_buffered_failure_diagnostics(
        source: &mut Self::Error,
        visitor: &mut crate::SourceDiagnosticVisitor<'_>,
    ) -> Result<std::ops::ControlFlow<()>, crate::SourceDiagnosticFinalizationError> {
        source.visit_diagnostics(
            <Self as SourceModel>::visit_source_failure_diagnostics,
            visitor,
        )
    }

    fn with_buffered_source(
        operation: &crate::ModelOperation<'_, '_, '_, Self::Error>,
        source: BufferedSource<'_>,
        visitor: &mut ModelVisitor<'_>,
    ) -> Result<Projection, Self::Error> {
        if source.consumption() == BufferedConsumption::Owned
            && let SourceNode::Object(object) = source.node()
        {
            // TODO: Preserve the original account and transfer member failure before local cleanup.
            let projected = try_visit_source_members(object, &mut |_, _| {
                Err(SourceShapeError::Mismatch {
                    expected: SourceShape::Null,
                    found: SourceShape::Object,
                })
            })
            .map_err(|error| match error {
                ProjectionVisitError::Projection { source } => source.into(),
                ProjectionVisitError::Visitor { source } => ModelProjectionError::Domain { source },
            })?;
            return match projected {
                Projection::Completed => Ok(visitor(&()).into()),
                Projection::Stopped => Ok(Projection::Stopped),
            };
        }
        // TODO: Admit the child mapper and returned outcome before their construction.
        operation
            .with_child(
                |source| ModelProjectionError::Domain { source },
                |child| {
                    <Self as SourceModel>::with_source(child, source.node(), visitor)
                        .map(ControlFlow::Continue)
                },
            )
            .map(|outcome| match outcome {
                ControlFlow::Continue(projected) => projected,
                ControlFlow::Break(()) => Projection::Stopped,
            })
    }
}
