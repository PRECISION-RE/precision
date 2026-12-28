use std::error::Error;

/// A stored root's original model refusal, retained in the Journal's diagnostic custody.
#[derive(Debug, thiserror::Error)]
#[error("stored root model refused")]
pub struct StoredModelRefusal<Domain: Error + 'static> {
    /// Original schema or domain refusal reported by the model.
    #[source]
    pub source: Domain,
}
