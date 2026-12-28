use precision_claims::NamespaceId;
use precision_resource_bounds::{IdentityBounds, ResourceBound};
use thiserror::Error;

/// Producing resource evidence inconsistent with its retained namespace.
#[derive(Debug, Error)]
pub enum DerivedAttestationError {
    /// Actual producing capabilities belong to another content configuration.
    #[error("resource identity differs for namespace {namespace:?}")]
    IdentityMismatch {
        /// Refused publication scope.
        namespace: NamespaceId,
        /// Registered content configuration.
        expected: IdentityBounds,
        /// Configuration of the actual producing run.
        actual: IdentityBounds,
    },
    /// A completed execution has no producing evidence.
    #[error("namespace {namespace:?} has no producing resource attestation")]
    Missing {
        /// Completed scope without evidence.
        namespace: NamespaceId,
    },
    /// Evidence has no completed execution in the same catalog.
    #[error("namespace {namespace:?} has unexpected resource attestation")]
    Unexpected {
        /// Orphan or unproduced scope.
        namespace: NamespaceId,
    },
    /// Stored key is not a complete binary namespace digest.
    #[error("resource attestation key has {length} bytes")]
    KeyLength {
        /// Actual refused key size.
        length: usize,
    },
    /// Stored value cannot be interpreted by the resource owner.
    #[error("resource attestation decoding failed for namespace {namespace:?}")]
    Decoding {
        /// Refused producing scope.
        namespace: NamespaceId,
        /// Original decoder failure.
        #[source]
        source: serde_json::Error,
    },
    /// Stored evidence differs from its deterministic representation.
    #[error("resource attestation is not canonical for namespace {namespace:?}")]
    NonCanonical {
        /// Refused producing scope.
        namespace: NamespaceId,
    },
    /// One bound is recorded on both sides of the same producing run.
    #[error("resource {bound} occurs in identity and attestation for {namespace:?}")]
    IdentityOverlap {
        /// Refused producing scope.
        namespace: NamespaceId,
        /// Inconsistent declared resource.
        bound: ResourceBound,
    },
}
