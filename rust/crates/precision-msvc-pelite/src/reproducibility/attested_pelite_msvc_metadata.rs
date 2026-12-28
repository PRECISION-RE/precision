use crate::PeliteMsvcMetadata;
use precision_msvc::MsvcMetadata;
use precision_reproducibility::{
    ArtifactIdentity, DescriptorError, ProviderDescriptor, ProviderReproducibility,
};

/// Immutable compiled provider with its complete owner-attested implementation identity.
#[derive(Debug, Clone)]
pub struct AttestedPeliteMsvcMetadata {
    descriptor: ProviderDescriptor,
}

impl PeliteMsvcMetadata {
    /// Constructs an immutable provider attested by the actual compiled composition.
    ///
    /// The artifact must cover this implementation and every semantic dependency.
    ///
    /// # Errors
    ///
    /// Refused descriptor text or configuration encoding.
    pub fn attested(
        artifact: ArtifactIdentity,
    ) -> Result<AttestedPeliteMsvcMetadata, DescriptorError> {
        Self::attested_declaring(artifact, None)
    }

    /// Constructs the provider attested by the compiled composition, declaring `semantics_version` when given.
    ///
    /// # Errors
    ///
    /// Refused descriptor text or configuration encoding.
    pub fn attested_declaring(
        artifact: ArtifactIdentity,
        semantics_version: Option<&str>,
    ) -> Result<AttestedPeliteMsvcMetadata, DescriptorError> {
        let descriptor = match semantics_version {
            Some(semantics) => ProviderDescriptor::compiled_with_semantics(
                env!("CARGO_PKG_NAME"),
                env!("CARGO_PKG_VERSION"),
                semantics,
                artifact,
                &(),
            )?,
            None => ProviderDescriptor::compiled(
                env!("CARGO_PKG_NAME"),
                env!("CARGO_PKG_VERSION"),
                artifact,
                &(),
            )?,
        };
        Ok(AttestedPeliteMsvcMetadata { descriptor })
    }
}

impl MsvcMetadata for AttestedPeliteMsvcMetadata {
    fn resource_declarations(&self) -> precision_resource_bounds::BoundDeclarations {
        PeliteMsvcMetadata.resource_declarations()
    }

    fn recover_seh4(
        &self,
        image: &precision_loader::LoadedImage,
        bytes: &[u8],
        request: &precision_msvc::Seh4ScopeRequest<'_>,
        budget: &mut precision_pass_host::PassBudget<'_>,
    ) -> Result<Option<precision_msvc::Seh4ScopeTable>, precision_msvc::SehRecoveryError> {
        PeliteMsvcMetadata.recover_seh4(image, bytes, request, budget)
    }

    fn reproducibility(&self) -> ProviderReproducibility {
        ProviderReproducibility::Attested(self.descriptor.clone())
    }
    fn recover_exception(
        &self,
        image: &precision_loader::LoadedImage,
        bytes: &[u8],
        address: precision_binary_model::VirtualAddress,
        budget: &mut precision_pass_host::PassBudget<'_>,
    ) -> Result<Option<precision_cpp::ExceptionFunction>, precision_msvc::MsvcRecoveryError> {
        PeliteMsvcMetadata.recover_exception(image, bytes, address, budget)
    }
    fn recover(
        &self,
        image: &precision_loader::LoadedImage,
        bytes: &[u8],
        budget: &mut precision_pass_host::PassBudget<'_>,
    ) -> Result<precision_msvc::MsvcMetadataRecovery, precision_pass_host::PassStop> {
        PeliteMsvcMetadata.recover(image, bytes, budget)
    }
}
