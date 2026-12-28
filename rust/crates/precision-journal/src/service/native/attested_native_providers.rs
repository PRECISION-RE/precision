use precision_binary_model::{ImageStage, InputIdentity, VirtualAddress};
use precision_claims::{AnalysisRequest, NativeReference, Producer, ProducerName, ProducerVersion};
use precision_loader::HostedInput;
use precision_reproducibility::{ArtifactIdentity, ProviderDescriptor};
use precision_resource_bounds::IdentityBounds;

use super::constants::{ANALYSIS_SEMANTICS_VERSION, QUALIFICATION_DOMAIN};
use super::{NativeIdentityError, NativePreparationError, StaticCacheIdentity};
use crate::{CacheIdentity, DerivedRecipe};

/// Descriptors observed from the actual providers during this preparation.
pub(super) struct AttestedNativeProviders<'a> {
    pub(super) load_origin: ProviderDescriptor,
    pub(super) decoder: ProviderDescriptor,
    pub(super) metadata: Option<ProviderDescriptor>,
    pub(super) artifact: &'a ArtifactIdentity,
}

impl AttestedNativeProviders<'_> {
    pub(super) fn cache_identity(
        &self,
        input: InputIdentity,
        additional_entries: &[VirtualAddress],
        minimum_string_characters: u32,
        bounds: &IdentityBounds,
    ) -> Result<CacheIdentity, NativeIdentityError> {
        let (identity_schema, native_report_schema) = StaticCacheIdentity::schemas();
        StaticCacheIdentity::builder()
            .identity_schema(identity_schema)
            .native_report_schema(native_report_schema)
            .load_origin(&self.load_origin)
            .primary_decoder(&self.decoder)
            .maybe_metadata(self.metadata.as_ref())
            .native_artifact(self.artifact)
            .additional_entries(additional_entries)
            .minimum_string_characters(minimum_string_characters)
            .bounds(bounds)
            .build()
            .identity(input)
    }

    pub(super) fn recipe(
        self,
        loaded: &HostedInput,
        additional_entries: Vec<VirtualAddress>,
        minimum_string_characters: u32,
        bounds: IdentityBounds,
    ) -> Result<DerivedRecipe, NativePreparationError> {
        let input = loaded.image().identity();
        let identity = self.cache_identity(
            input,
            &additional_entries,
            minimum_string_characters,
            &bounds,
        )?;
        let producer = Producer::builder()
            .name(ProducerName::new(
                precision_static_analysis::RECURSIVE_ANALYSIS_PASS_NAME,
            )?)
            .version(ProducerVersion::new(ANALYSIS_SEMANTICS_VERSION)?)
            .build();
        let request = AnalysisRequest::builder()
            .input(input)
            .producer(producer)
            .additional_entries(additional_entries)
            .minimum_string_characters(minimum_string_characters)
            .build();
        Ok(DerivedRecipe::builder()
            .identity(identity)
            .request(request)
            .stage(ImageStage::FileImage)
            .mapping(precision_static_analysis::mapping_identity(
                loaded.image().mapping(),
            )?)
            .load_origin(self.load_origin)
            .decoder(self.decoder)
            .maybe_metadata(self.metadata)
            .artifact(self.artifact.clone())
            .bounds(bounds)
            .qualification(InputIdentity::of_content(QUALIFICATION_DOMAIN))
            .scope(vec![NativeReference::output_scope(input)])
            .build())
    }

    pub(super) fn validate_recipe(
        &self,
        recipe: &DerivedRecipe,
        loaded: &HostedInput,
        entries: &[VirtualAddress],
        minimum_string_characters: u32,
        identity: &CacheIdentity,
        bounds: &IdentityBounds,
    ) -> Result<(), NativePreparationError> {
        let input = loaded.image().identity();
        let mapping = precision_static_analysis::mapping_identity(loaded.image().mapping())?;
        for (matches, field) in [
            (&recipe.identity == identity, "cache identity"),
            (recipe.request.input == input, "input"),
            (
                recipe.request.additional_entries == entries,
                "additional entry points",
            ),
            (
                recipe.request.minimum_string_characters == minimum_string_characters,
                "minimum string size",
            ),
            (
                recipe.request.producer.name().as_str()
                    == precision_static_analysis::RECURSIVE_ANALYSIS_PASS_NAME,
                "producer",
            ),
            (
                recipe.request.producer.version().as_str() == ANALYSIS_SEMANTICS_VERSION,
                "analysis semantics",
            ),
            (recipe.stage == ImageStage::FileImage, "stage"),
            (recipe.mapping == mapping, "mapping"),
            (recipe.load_origin == self.load_origin, "loader"),
            (recipe.decoder == self.decoder, "decoder"),
            (recipe.metadata == self.metadata, "metadata"),
            (&recipe.artifact == self.artifact, "artifact"),
            (&recipe.bounds == bounds, "bounds"),
            (
                recipe.qualification == InputIdentity::of_content(QUALIFICATION_DOMAIN),
                "qualification",
            ),
            (
                recipe.scope == [NativeReference::output_scope(input)],
                "scope",
            ),
        ] {
            if !matches {
                return Err(NativePreparationError::RecipeInput { field });
            }
        }
        Ok(())
    }
}
