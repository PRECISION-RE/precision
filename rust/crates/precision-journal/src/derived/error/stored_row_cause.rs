use std::{error::Error, fmt};

use super::stored_row_diagnostic::StoredRowDiagnostic;
use precision_resource_bounds::DetachedMemoryReservation;
use precision_wire_model::{ProjectionError, SourceDiagnosticFinalizationError};
use triomphe::{Arc, UniqueArc};

/// Immutable original stored-row cause with inseparable resource custody.
pub struct StoredRowCause {
    inner: Option<Arc<StoredRowCauseBacking>>,
}

pub(super) struct StoredRowCauseBacking {
    pub(super) payload: Option<Arc<dyn StoredRowDiagnostic>>,
    pub(super) custody: Option<DetachedMemoryReservation>,
}

impl Drop for StoredRowCauseBacking {
    fn drop(&mut self) {
        drop(self.payload.take());
    }
}

impl StoredRowCause {
    #[cfg(test)]
    pub(crate) fn visit_diagnostics(
        &mut self,
        visitor: &mut precision_wire_model::SourceDiagnosticVisitor<'_>,
    ) -> Result<std::ops::ControlFlow<()>, precision_wire_model::SourceDiagnosticFinalizationError>
    {
        self.visit_retained_diagnostics(visitor)
            .map(|visited| visited.map_continue(|_| ()))
    }

    pub(crate) fn visit_retained_diagnostics(
        &mut self,
        visitor: &mut precision_wire_model::SourceDiagnosticVisitor<'_>,
    ) -> Result<
        std::ops::ControlFlow<(), &mut DetachedMemoryReservation>,
        precision_wire_model::SourceDiagnosticFinalizationError,
    > {
        let missing = || {
            SourceDiagnosticFinalizationError::Projection(ProjectionError::UnreportedTypedFailure)
        };
        let owner = self.inner.as_mut().ok_or_else(missing)?;
        let backing = Arc::get_mut(owner).ok_or(SourceDiagnosticFinalizationError::SharedOwner)?;
        let custody = backing.custody.as_mut().ok_or_else(missing)?;
        let payload = backing.payload.as_mut().ok_or_else(missing)?;
        let visited = Arc::get_mut(payload)
            .ok_or(SourceDiagnosticFinalizationError::SharedOwner)?
            .visit_diagnostics(visitor)?;
        Ok(visited.map_continue(|()| custody))
    }

    pub(super) fn from_prepared(
        mut prepared: UniqueArc<StoredRowCauseBacking>,
        payload: Arc<dyn StoredRowDiagnostic>,
    ) -> Self {
        prepared.payload = Some(payload);
        Self {
            inner: Some(prepared.shareable()),
        }
    }
}

impl Clone for StoredRowCause {
    fn clone(&self) -> Self {
        Self {
            inner: self.inner.clone(),
        }
    }
}

impl fmt::Debug for StoredRowCause {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(source) = self.source() {
            return fmt::Debug::fmt(source, formatter);
        }
        formatter.write_str("missing stored-row cause")
    }
}

impl fmt::Display for StoredRowCause {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(source) = self.source() {
            return fmt::Display::fmt(source, formatter);
        }
        formatter.write_str("missing stored-row cause")
    }
}

impl Error for StoredRowCause {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        self.inner.as_deref()?.payload.as_deref()?.source()
    }
}

impl Drop for StoredRowCause {
    fn drop(&mut self) {
        if let Some(inner) = self.inner.take()
            && let Some(unique) = Arc::into_unique(inner)
        {
            drop(UniqueArc::into_inner(unique));
        }
    }
}
