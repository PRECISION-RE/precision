//! Immutable implementation attestations supplied by trusted provider owners.

#![forbid(unsafe_code)]

mod identity;

pub use identity::{
    ArtifactIdentity, ArtifactIdentityKind, DescriptorError, FrozenInputIdentity,
    ProviderConfiguration, ProviderDescriptor, ProviderName, ProviderNameKind,
    ProviderReproducibility, ProviderVersion, ProviderVersionKind, UncachedReason,
};
