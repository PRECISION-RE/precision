use crate::ResourceLimit;
use precision_decimal_integer::{DecimalSourceError, DecimalText};
use precision_wire_model::{ModelVisitor, Projection, SourceModel, SourceNode};

impl SourceModel for ResourceLimit {
    type Error = DecimalSourceError;

    fn visit_source_failure_diagnostics(
        source: &mut Self::Error,
        visitor: &mut precision_wire_model::SourceDiagnosticVisitor<'_>,
    ) -> Result<std::ops::ControlFlow<()>, precision_wire_model::SourceDiagnosticFinalizationError>
    {
        source.visit_diagnostics(visitor)
    }

    fn with_source(
        operation: &::precision_wire_model::ModelOperation<'_, '_, '_, Self::Error>,
        source: SourceNode<'_>,
        visitor: &mut ModelVisitor<'_>,
    ) -> Result<Projection, Self::Error> {
        DecimalText::<u64>::with_source(operation, source, visitor)
    }
}
