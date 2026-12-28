use std::{any::Any, fmt};

/// Receives each exclusive diagnostic lease before final publication.
/// Dropping a lease restores its custody to the retained diagnostic.
pub type SourceDiagnosticVisitor<'visitor> = dyn FnMut(
        super::SourceDiagnosticLease,
    ) -> Result<std::ops::ControlFlow<()>, SourceDiagnosticFinalizationError>
    + 'visitor;

/// Provider-owned diagnostic backing and its unique retirement operation.
///
/// The provider defines the admission contract for these parts.
/// The provider transfers its sole handle and retains no aliases.
/// The retirement operation releases the complete transferred backing.
pub type SourceDiagnosticParts = (
    triomphe::Arc<dyn Any + Send + Sync>,
    fn(triomphe::Arc<dyn Any + Send + Sync>),
);

/// Refusal to finalize provider-owned diagnostic custody.
#[derive(Debug, thiserror::Error)]
pub enum SourceDiagnosticFinalizationError {
    /// The provider retained an additional handle to uniquely transferred backing.
    #[error("diagnostic owner is not unique")]
    SharedOwner,
    /// The provider cannot recognize the original owner type.
    #[error("diagnostic owner type is not recognized")]
    OwnerTypeMismatch,
    /// The provider's workspace did not issue this diagnostic owner.
    #[error("diagnostic owner belongs to a different workspace")]
    WorkspaceMismatch,
    /// An earlier scoped projection failure remains authoritative.
    #[error("diagnostic finalization projection failed")]
    Projection(#[source] crate::ProjectionError),
    /// The provider retained its typed finalization refusal.
    #[error("diagnostic finalization refused")]
    Scratch(#[source] super::ScratchRefusal),
}

/// Owned provider-defined diagnostic release capability.
///
/// Ownership alone does not certify a provider's admission or source validity.
pub struct SourceDiagnosticCustody {
    parts: Option<SourceDiagnosticParts>,
}

impl SourceDiagnosticCustody {
    pub(super) fn new(parts: SourceDiagnosticParts) -> Self {
        Self { parts: Some(parts) }
    }

    #[expect(
        clippy::expect_used,
        reason = "the parts are taken only by the drop of the custody"
    )]
    pub(super) fn owner_mut(
        &mut self,
    ) -> Result<&mut (dyn Any + Send + Sync), SourceDiagnosticFinalizationError> {
        let (owner, _) = self.parts.as_mut().expect("live diagnostic custody");
        triomphe::Arc::get_mut(owner).ok_or(SourceDiagnosticFinalizationError::SharedOwner)
    }
}

impl fmt::Debug for SourceDiagnosticCustody {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("SourceDiagnosticCustody")
            .finish_non_exhaustive()
    }
}

impl Drop for SourceDiagnosticCustody {
    fn drop(&mut self) {
        if let Some((owner, retire)) = self.parts.take() {
            retire(owner);
        }
    }
}
