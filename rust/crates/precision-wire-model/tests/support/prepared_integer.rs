use super::wire_model::{
    ModelOperation, ModelProjectionError, ModelVisitor, Projection, ScalarSourceError,
    SourceConstruction, SourceContract, SourceModel, SourceNode, StagedSource,
};
use std::ops::ControlFlow;

pub(super) struct PreparedInteger;

impl SourceModel for PreparedInteger {
    type Error = ScalarSourceError;
    const SOURCE_CONTRACT: SourceContract = SourceContract::Staged;

    fn visit_source_failure_diagnostics(
        source: &mut Self::Error,
        visitor: &mut super::wire_model::SourceDiagnosticVisitor<'_>,
    ) -> Result<ControlFlow<()>, super::wire_model::SourceDiagnosticFinalizationError> {
        <u8 as SourceModel>::visit_source_failure_diagnostics(source, visitor)
    }

    fn with_source(
        operation: &ModelOperation<'_, '_, '_, Self::Error>,
        source: SourceNode<'_>,
        visitor: &mut ModelVisitor<'_>,
    ) -> Result<Projection, Self::Error> {
        <u8 as SourceModel>::with_source(operation, source, visitor)
    }

    fn with_staged_source(
        operation: &ModelOperation<'_, '_, '_, ModelProjectionError<Self::Error>>,
        source: StagedSource<'_>,
        visitor: &mut ModelVisitor<'_>,
    ) -> Result<Projection, ModelProjectionError<Self::Error>> {
        match operation.with_child(
            |source| ModelProjectionError::Domain { source },
            |child| Self::with_source(child, source.node(), visitor).map(ControlFlow::Continue),
        )? {
            ControlFlow::Continue(projection) => Ok(projection),
            ControlFlow::Break(()) => Ok(Projection::Stopped),
        }
    }
}

impl SourceConstruction for PreparedInteger {
    type Value = u8;

    fn construct_direct(
        operation: &ModelOperation<'_, '_, '_, Self::Error>,
        source: SourceNode<'_>,
    ) -> Result<ControlFlow<(), Self::Value>, Self::Error> {
        <u8 as SourceConstruction>::construct_direct(operation, source)
    }

    fn construct_staged(
        operation: &ModelOperation<'_, '_, '_, ModelProjectionError<Self::Error>>,
        source: StagedSource<'_>,
    ) -> Result<ControlFlow<(), Self::Value>, ModelProjectionError<Self::Error>> {
        operation.with_child(
            |source| ModelProjectionError::Domain { source },
            |child| Self::construct_direct(child, source.node()),
        )
    }
}
