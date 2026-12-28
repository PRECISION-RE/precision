use precision_reproducibility::{ArtifactIdentity, ProviderDescriptor, ProviderVersion};

/// The realisation of one provider: the exact version and artifact that run it.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub(crate) struct ProviderRealisation {
    version: ProviderVersion,
    artifact: ArtifactIdentity,
}

impl ProviderRealisation {
    /// The realisation of an attested provider descriptor.
    pub(crate) fn of(descriptor: &ProviderDescriptor) -> Self {
        Self {
            version: descriptor.version.clone(),
            artifact: descriptor.artifact.clone(),
        }
    }
}
