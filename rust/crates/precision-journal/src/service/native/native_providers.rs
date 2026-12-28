use precision_binary_model::VirtualAddress;
use precision_decoder::Decoder;
use precision_loader::HostedInput;
use precision_msvc::MsvcMetadata;
use precision_reproducibility::{ArtifactIdentity, UncachedReason};
use precision_resource_bounds::IdentityBounds;

use super::attested_native_providers::AttestedNativeProviders;
use super::{NativePreparationError, ProviderAttestationError, ProviderRole, descriptor};
use crate::DerivedRecipe;

/// Providers and build identity used by one native execution.
#[derive(Debug, Clone, Copy, bon::Builder)]
pub struct NativeProviders<'a> {
    /// Decoder used for recursive discovery and rooted qualification.
    pub decoder: &'a dyn Decoder,
    /// Optional metadata implementation used in discovery.
    pub metadata: Option<&'a dyn MsvcMetadata>,
    /// Build identity of the native execution composition.
    pub artifact: Option<&'a ArtifactIdentity>,
}

impl<'a> NativeProviders<'a> {
    pub(super) fn attest(
        self,
        loaded: &HostedInput,
    ) -> Result<AttestedNativeProviders<'a>, ProviderAttestationError> {
        let load_origin = descriptor(loaded.origin().clone(), ProviderRole::LoadOrigin)?;
        let decoder = descriptor(self.decoder.reproducibility(), ProviderRole::PrimaryDecoder)?;
        let metadata = self
            .metadata
            .map(|provider| descriptor(provider.reproducibility(), ProviderRole::Metadata))
            .transpose()?;
        let artifact = self.artifact.ok_or_else(|| {
            ProviderAttestationError::builder()
                .provider(ProviderRole::NativeAnalysis)
                .cause(UncachedReason::MissingArtifact)
                .build()
        })?;
        Ok(AttestedNativeProviders {
            load_origin,
            decoder,
            metadata,
            artifact,
        })
    }

    /// Derives the complete selection recipe from the actual hosted load and providers.
    ///
    /// # Errors
    ///
    /// Provider attestation, exact mapping or identity refusal.
    pub fn recipe(
        self,
        loaded: &HostedInput,
        additional_entries: Vec<VirtualAddress>,
        minimum_string_characters: u32,
        bounds: IdentityBounds,
    ) -> Result<DerivedRecipe, NativePreparationError> {
        self.attest(loaded)?.recipe(
            loaded,
            additional_entries,
            minimum_string_characters,
            bounds,
        )
    }
}
