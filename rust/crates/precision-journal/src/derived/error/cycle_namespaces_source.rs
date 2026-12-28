use std::ops::ControlFlow;

use precision_claims::NamespaceId;
use precision_wire_model::{
    Buffered, BufferedSource, BufferedSourceConstruction, BufferedSourceModel, ModelOperation,
    ModelVisitor, Projection, SequenceModelError, SourceConstruction, SourceModel, SourceNode,
    extend_source_sequence,
};

/// Complete component membership with capacity retained through source consumption.
#[derive(Debug)]
pub(super) struct CycleNamespacesSource;

fn with_namespaces<Model: SourceConstruction<Value = NamespaceId>>(
    operation: &ModelOperation<'_, '_, '_, SequenceModelError<Model::Error>>,
    source: SourceNode<'_>,
    visitor: &mut ModelVisitor<'_>,
) -> Result<Projection, SequenceModelError<Model::Error>> {
    let mut charged = None;
    let mut namespaces = Vec::new();
    let outcome = match extend_source_sequence::<Model>(
        operation.context(),
        source,
        &mut namespaces,
        &mut charged,
    ) {
        Ok(ControlFlow::Continue(())) => Ok(visitor(&namespaces).into()),
        Ok(ControlFlow::Break(())) => Ok(Projection::Stopped),
        Err(source) => operation.fail(source).map(|_| Projection::Stopped),
    };
    drop(namespaces);
    drop(charged);
    if outcome.is_ok()
        && precision_wire_model::projection_checkpoint()
            .map_err(|source| {
                SequenceModelError::Elements(precision_wire_model::CollectionSourceError::Producer(
                    source,
                ))
            })?
            .is_break()
    {
        return Ok(Projection::Stopped);
    }
    outcome
}

impl SourceModel for CycleNamespacesSource {
    type Error = <Vec<NamespaceId> as SourceModel>::Error;

    fn visit_source_failure_diagnostics(
        source: &mut Self::Error,
        visitor: &mut precision_wire_model::SourceDiagnosticVisitor<'_>,
    ) -> Result<ControlFlow<()>, precision_wire_model::SourceDiagnosticFinalizationError> {
        <Vec<NamespaceId> as SourceModel>::visit_source_failure_diagnostics(source, visitor)
    }

    fn with_source(
        operation: &ModelOperation<'_, '_, '_, Self::Error>,
        source: SourceNode<'_>,
        visitor: &mut ModelVisitor<'_>,
    ) -> Result<Projection, Self::Error> {
        with_namespaces::<NamespaceId>(operation, source, visitor)
    }
}

impl BufferedSourceModel for CycleNamespacesSource {
    type Error = <Vec<NamespaceId> as BufferedSourceModel>::Error;

    fn visit_buffered_failure_diagnostics(
        source: &mut Self::Error,
        visitor: &mut precision_wire_model::SourceDiagnosticVisitor<'_>,
    ) -> Result<ControlFlow<()>, precision_wire_model::SourceDiagnosticFinalizationError> {
        <Vec<NamespaceId> as BufferedSourceModel>::visit_buffered_failure_diagnostics(
            source, visitor,
        )
    }

    fn with_buffered_source(
        operation: &ModelOperation<'_, '_, '_, Self::Error>,
        source: BufferedSource<'_>,
        visitor: &mut ModelVisitor<'_>,
    ) -> Result<Projection, Self::Error> {
        with_namespaces::<Buffered<NamespaceId>>(operation, source.node(), visitor)
    }
}

impl SourceConstruction for CycleNamespacesSource {
    type Value = Vec<NamespaceId>;

    fn construct_direct(
        operation: &ModelOperation<'_, '_, '_, Self::Error>,
        source: SourceNode<'_>,
    ) -> Result<ControlFlow<(), Self::Value>, Self::Error> {
        <Vec<NamespaceId> as SourceConstruction>::construct_direct(operation, source)
    }
}

impl BufferedSourceConstruction for CycleNamespacesSource {
    type Value = Vec<NamespaceId>;

    fn construct_buffered(
        operation: &ModelOperation<'_, '_, '_, Self::Error>,
        source: BufferedSource<'_>,
    ) -> Result<ControlFlow<(), Self::Value>, Self::Error> {
        <Vec<NamespaceId> as BufferedSourceConstruction>::construct_buffered(operation, source)
    }
}
