use precision_wire_model::{ModelVisitor, Projection, SourceModel, SourceNode};

use super::super::{IdentityBounds, RunAttestation};

/// The identity bounds are written as the attestation of a run is: an object of resource names to decimal limits.
///
/// The declared capacities of an item and the consumed bounds of a run share the one wire form, so they share the
/// one validation: names are resolved against the registry, a repeated name keeps its last value, and every
/// discarded value is validated.
impl SourceModel for IdentityBounds {
    type Error = <RunAttestation as SourceModel>::Error;

    fn visit_source_failure_diagnostics(
        source: &mut Self::Error,
        visitor: &mut precision_wire_model::SourceDiagnosticVisitor<'_>,
    ) -> Result<std::ops::ControlFlow<()>, precision_wire_model::SourceDiagnosticFinalizationError>
    {
        <RunAttestation as SourceModel>::visit_source_failure_diagnostics(source, visitor)
    }

    fn with_source(
        operation: &::precision_wire_model::ModelOperation<'_, '_, '_, Self::Error>,
        source: SourceNode<'_>,
        visitor: &mut ModelVisitor<'_>,
    ) -> Result<Projection, Self::Error> {
        <RunAttestation as SourceModel>::with_source(operation, source, visitor)
    }
}
