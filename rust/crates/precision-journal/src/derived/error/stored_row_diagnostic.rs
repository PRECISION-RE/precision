use std::{error::Error, ops::ControlFlow};

/// Typed diagnostic traversal retained before stored-row erasure.
pub(super) trait StoredRowDiagnostic: Error + Send + Sync {
    fn visit_diagnostics(
        &mut self,
        visitor: &mut precision_wire_model::SourceDiagnosticVisitor<'_>,
    ) -> Result<ControlFlow<()>, precision_wire_model::SourceDiagnosticFinalizationError>;
}
