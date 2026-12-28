use precision_reproducibility::{
    ArtifactIdentity, FrozenInputIdentity, ProviderConfiguration, ProviderDescriptor, ProviderName,
    ProviderVersion,
};
use serde::Serialize;

/// Semantic identity of one provider: what it computes, without the realisation that runs it.
///
/// A provider declaring a semantics version is identified by that version in place of its exact version and
/// artifact. A provider declaring none keeps its exact version and artifact, so its namespace stays exact.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct ProviderSemantics {
    name: ProviderName,
    configuration: ProviderConfiguration,
    frozen_inputs: Vec<FrozenInputIdentity>,
    declared_semantics: Option<ProviderVersion>,
    exact: Option<(ProviderVersion, ArtifactIdentity)>,
}

impl ProviderSemantics {
    /// The semantic identity of an attested provider descriptor.
    pub(crate) fn of(descriptor: &ProviderDescriptor) -> Self {
        let exact = match descriptor.declared_semantics {
            Some(_) => None,
            None => Some((descriptor.version.clone(), descriptor.artifact.clone())),
        };
        Self {
            name: descriptor.name.clone(),
            configuration: descriptor.configuration,
            frozen_inputs: descriptor.frozen_inputs.clone(),
            declared_semantics: descriptor.declared_semantics.clone(),
            exact,
        }
    }
}
