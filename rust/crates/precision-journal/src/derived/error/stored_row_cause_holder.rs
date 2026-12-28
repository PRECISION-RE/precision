use std::{error::Error, fmt, ops::ControlFlow};

use super::stored_row_diagnostic::StoredRowDiagnostic;

#[derive(Debug)]
pub(super) struct StoredRowCauseHolder<E> {
    pub(super) value: Option<E>,
    pub(super) traversal: precision_wire_model::SourceDiagnosticTraversal<E>,
}

impl<E: Error + 'static> fmt::Display for StoredRowCauseHolder<E> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(source) = &self.value {
            return fmt::Display::fmt(source, formatter);
        }
        formatter.write_str("missing stored-row cause")
    }
}

impl<E: Error + 'static> Error for StoredRowCauseHolder<E> {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        self.value.as_ref().map(|source| source as &dyn Error)
    }
}

impl<E: Error + Send + Sync + 'static> StoredRowDiagnostic for StoredRowCauseHolder<E> {
    fn visit_diagnostics(
        &mut self,
        visitor: &mut precision_wire_model::SourceDiagnosticVisitor<'_>,
    ) -> Result<ControlFlow<()>, precision_wire_model::SourceDiagnosticFinalizationError> {
        let value = self.value.as_mut().ok_or(
            precision_wire_model::SourceDiagnosticFinalizationError::Projection(
                precision_wire_model::ProjectionError::UnreportedTypedFailure,
            ),
        )?;
        (self.traversal)(value, visitor)
    }
}
