#[cfg(test)]
use super::super::super::{
    fact_metadata_mapping::FactMetadataMapping, stage_mapping::StageMapping,
};
#[cfg(test)]
use precision_claims::OutputScope;
use precision_claims::{AnalysisRequest, Producer};
use precision_contract::precision::analysis::v1 as wire;
#[cfg(test)]
use precision_journal::DerivedRecipe;
#[cfg(test)]
use precision_reproducibility::ProviderDescriptor;

#[cfg(test)]
mod tests;

/// Complete original recipe and provider metadata projection.
pub(crate) struct NativeRecipeMapping;

impl NativeRecipeMapping {
    pub(crate) fn producer(producer: &Producer) -> wire::NativeProducerIdentity {
        wire::NativeProducerIdentity {
            name: producer.name().as_str().to_owned(),
            version: producer.version().as_str().to_owned(),
            ..Default::default()
        }
    }

    pub(crate) fn request(request: &AnalysisRequest) -> wire::NativeAnalysisRequestRecord {
        wire::NativeAnalysisRequestRecord {
            input: request.input.to_string(),
            producer: Self::producer(&request.producer).into(),
            entry_points: request
                .additional_entries
                .iter()
                .map(|entry| entry.get())
                .collect(),
            minimum_string_characters: request.minimum_string_characters,
            ..Default::default()
        }
    }

    #[cfg(test)]
    fn provider(provider: &ProviderDescriptor) -> wire::NativeProviderDescriptor {
        wire::NativeProviderDescriptor {
            name: provider.name.as_str().to_owned(),
            version: provider.version.as_str().to_owned(),
            artifact: provider.artifact.as_str().to_owned(),
            configuration: provider.configuration.identity().to_string(),
            frozen_inputs: provider
                .frozen_inputs
                .iter()
                .map(|input| input.identity().to_string())
                .collect(),
            declared_semantics: provider
                .declared_semantics
                .as_ref()
                .map(|semantics| semantics.as_str().to_owned()),
            ..Default::default()
        }
    }

    #[cfg(test)]
    pub(crate) fn recipe(recipe: &DerivedRecipe) -> wire::NativeRecipe {
        wire::NativeRecipe {
            identity: wire::NativeCacheIdentity {
                input: recipe.identity.input().to_string(),
                producer: Self::producer(recipe.identity.producer()).into(),
                configuration: recipe.identity.configuration().identity().to_string(),
                ..Default::default()
            }
            .into(),
            request: Self::request(&recipe.request).into(),
            stage: StageMapping::stage(recipe.stage).into(),
            mapping: recipe.mapping.to_string(),
            load_origin: Self::provider(&recipe.load_origin).into(),
            decoder: Self::provider(&recipe.decoder).into(),
            metadata: recipe.metadata.as_ref().map(Self::provider).into(),
            artifact: recipe.artifact.as_str().to_owned(),
            bounds: recipe
                .bounds
                .iter()
                .map(|(bound, limit)| {
                    super::resource_mapping::NativeResourceMapping::limit(bound, limit)
                })
                .collect(),
            qualification: recipe.qualification.to_string(),
            scope: recipe.scope.iter().map(Self::scope).collect(),
            ..Default::default()
        }
    }

    #[cfg(test)]
    fn scope(scope: &OutputScope) -> wire::NativeOutputScope {
        use wire::native_output_scope::Scope;
        let scope = match scope {
            OutputScope::Address {
                input,
                stage,
                kinds,
            } => Scope::Address(Box::new(wire::NativeAddressScope {
                input: input.to_string(),
                stage: StageMapping::stage(*stage).into(),
                kinds: kinds
                    .iter()
                    .map(|kind| FactMetadataMapping::fact_kind(*kind).into())
                    .collect(),
                ..Default::default()
            })),
            OutputScope::Types { types, kinds } => Scope::Types(Box::new(wire::NativeTypeScope {
                type_ids: types.iter().map(ToString::to_string).collect(),
                kinds: kinds
                    .iter()
                    .map(|kind| FactMetadataMapping::fact_kind(*kind).into())
                    .collect(),
                ..Default::default()
            })),
        };
        wire::NativeOutputScope {
            scope: Some(scope),
            ..Default::default()
        }
    }
}
