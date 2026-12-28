use super::ProviderRole;
use precision_reproducibility::UncachedReason;
use thiserror::Error;

/// Actual used provider has no admitted implementation attestation.
#[derive(Debug, bon::Builder, Error)]
#[error("native provider {provider:?} attestation is refused")]
pub struct ProviderAttestationError {
    /// Actual provider role.
    pub provider: ProviderRole,
    /// Original provider qualification cause.
    #[source]
    pub cause: UncachedReason,
}
