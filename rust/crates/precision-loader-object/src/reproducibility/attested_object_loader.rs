use crate::ObjectLoader;
use precision_loader::Loader;
use precision_reproducibility::{
    ArtifactIdentity, DescriptorError, ProviderDescriptor, ProviderReproducibility,
};

/// Immutable compiled provider with its complete owner-attested implementation identity.
#[derive(Debug, Clone)]
pub struct AttestedObjectLoader {
    descriptor: ProviderDescriptor,
}

impl ObjectLoader {
    /// Constructs an immutable provider attested by the actual compiled composition.
    ///
    /// The artifact must cover this implementation and every semantic dependency.
    ///
    /// # Errors
    ///
    /// Refused descriptor text or configuration encoding.
    pub fn attested(artifact: ArtifactIdentity) -> Result<AttestedObjectLoader, DescriptorError> {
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
    ) -> Result<AttestedObjectLoader, DescriptorError> {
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
        Ok(AttestedObjectLoader { descriptor })
    }
}

impl Loader for AttestedObjectLoader {
    fn reproducibility(&self) -> ProviderReproducibility {
        ProviderReproducibility::Attested(self.descriptor.clone())
    }
    fn resource_declarations(&self) -> precision_resource_bounds::BoundDeclarations {
        ObjectLoader.resource_declarations()
    }

    fn load_in_context(
        &self,
        input: &[u8],
        context: &precision_pass_host::PassContext,
    ) -> Result<precision_loader::LoadedImage, precision_loader::LoadError> {
        ObjectLoader.load_in_context(input, context)
    }
}
