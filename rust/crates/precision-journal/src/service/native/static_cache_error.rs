use thiserror::Error;

/// Typed failure during hosted native cache preparation.
#[derive(Debug, Error)]
pub enum StaticCacheError {
    /// Complete native namespace preparation failed within the hosted pass.
    #[error("native namespace preparation is refused")]
    Native(#[from] super::NativePreparationError),
    /// Shared complete native configuration identity failed.
    #[error("native analysis identity is refused")]
    Identity(#[from] crate::NativeIdentityError),
    /// Journal lookup failed without changing the analysis snapshot.
    #[error("native analysis cache lookup failed")]
    Journal(#[from] crate::JournalError),
    /// A published report has intact bytes but fails typed or canonical validation.
    #[error("stored report {publication} cannot be decoded from content {content}")]
    StoredPayload {
        /// The namespace and its exact publication.
        publication: precision_binary_model::InputIdentity,
        /// The rejected payload.
        content: precision_binary_model::InputIdentity,
        /// Original failure, retained for local diagnostics.
        #[source]
        source: precision_project_format::RecordError,
    },
    /// A new report could not be encoded before publication.
    #[error("native analysis cache payload is refused")]
    Payload(#[source] precision_project_format::RecordError),
}
