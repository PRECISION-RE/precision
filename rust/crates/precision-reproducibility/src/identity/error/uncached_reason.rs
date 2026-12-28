use thiserror::Error;

/// Typed reason a provider cannot attest immutable reproducibility.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum UncachedReason {
    /// The implementation supplies no reproducibility contract.
    #[error("provider reproducibility is unknown")]
    UnknownProvider,
    /// Output-affecting state can change while the provider remains retained.
    #[error("provider semantic configuration is mutable")]
    MutableConfiguration,
    /// The executed implementation has no complete build discriminator.
    #[error("provider implementation artifact is unidentified")]
    MissingArtifact,
    /// External semantic content is not captured with an exact identity.
    #[error("provider external semantic input is unidentified")]
    UnidentifiedExternalInput,
}
