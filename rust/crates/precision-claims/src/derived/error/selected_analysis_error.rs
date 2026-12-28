use crate::NamespaceId;
use thiserror::Error;

/// Conflicting persisted configuration for one recipe namespace.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum SelectedAnalysisError {
    /// One namespace names unequal requests or selection attributions.
    #[error("selected analysis namespace has conflicting configuration")]
    ConflictingNamespace {
        /// Namespace requiring one exact selection record.
        namespace: NamespaceId,
    },
}
