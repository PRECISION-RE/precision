use crate::CacheIdentity;
use crate::derived::{ProviderRealisation, ProviderSemantics, Realisation, SemanticRecipe};
use precision_binary_model::{ImageStage, InputIdentity};
use precision_claims::{AnalysisRequest, NamespaceId, OutputScope};
use precision_project_format::{
    CanonicalStoredMembers, EmissionError, EmissionMode, EmissionSink, ModelSourceError,
    StoredMemberLiteral, StoredMemberValidation, StoredObjectModel,
};
use precision_reproducibility::{ArtifactIdentity, ArtifactIdentityKind, ProviderDescriptor};
use precision_resource_bounds::{IdentityBounds, ResourceAdmission};
use precision_wire_model::{
    CollectionSourceError, ModelProjectionError, ObjectModelError, Projection,
};
use serde::{Deserialize, Serialize};

/// Complete admitted native implementation, request and image recipe.
///
/// It holds the semantic recipe and the realisation that runs it: the cache identity, the artifact and the
/// provider versions and artifacts.
#[derive(
    Debug,
    Clone,
    PartialEq,
    Eq,
    bon::Builder,
    Serialize,
    Deserialize,
    precision_wire_model_derive::WireModel,
    precision_wire_model_derive::WireSource,
)]
#[serde(deny_unknown_fields)]
#[wire(view = DerivedRecipeView)]
#[wire_source(error = DerivedRecipeSourceError)]
pub struct DerivedRecipe {
    /// Input, cache producer and configuration digest of the realisation.
    pub identity: CacheIdentity,
    /// Complete reconstructible request.
    pub request: AnalysisRequest,
    /// Source image interpretation.
    pub stage: ImageStage,
    /// Complete mapped file/runtime ranges identity.
    pub mapping: InputIdentity,
    /// Attestation retained by actual loading.
    pub load_origin: ProviderDescriptor,
    /// Actual instruction provider.
    pub decoder: ProviderDescriptor,
    /// Actual metadata provider, when used.
    pub metadata: Option<ProviderDescriptor>,
    /// Production implementation artifact.
    pub artifact: ArtifactIdentity,
    /// Resource limits recorded in the namespace identity.
    pub bounds: IdentityBounds,
    /// Qualification implementation discriminator.
    pub qualification: InputIdentity,
    /// Actual complete replaceable output ownership, including empty executions.
    pub scope: Vec<OutputScope>,
}

macro_rules! stored_recipe_members {
    ($($index:literal: $name:literal => $project:ident $(::<$model:ty $(, $fields:literal)?>)? => $error:ident),+ $(,)?) => {
        impl StoredObjectModel<11> for DerivedRecipe {
            const MEMBERS: [&'static str; 11] = [$($name),+];
            const OBSERVED_SECOND_IDENTITY_BOUNDS: bool = true;
            const OBSERVED_TERMINAL_PROVES_LAYOUT: bool = true;
            const OBSERVED_LITERALS: &'static [StoredMemberLiteral] = &[
                StoredMemberLiteral::object::<ProviderDescriptor, 6>(),
                StoredMemberLiteral::object::<CacheIdentity, 3>(),
                StoredMemberLiteral::object::<ProviderDescriptor, 6>(),
                StoredMemberLiteral::SHA256,
                StoredMemberLiteral::optional_object::<ProviderDescriptor, 6>(),
                StoredMemberLiteral::SHA256,
                StoredMemberLiteral::object::<AnalysisRequest, 4>(),
                StoredMemberLiteral::OUTPUT_SCOPES,
                StoredMemberLiteral::IMAGE_STAGE,
            ];

            fn project_member<A: ResourceAdmission + ?Sized>(
                members: &CanonicalStoredMembers<'_, '_, '_, '_, A, 11>,
                index: usize,
                emission: Option<(EmissionMode, &mut dyn EmissionSink)>,
            ) -> Result<Option<Projection>, ModelSourceError<A::Error, Self::Error, EmissionError>> {
                match index {
                    $($index => members.$project$(::<$model $(, $fields)?>)?(index, emission).map_err(|source|
                        source.map_domain(|source| recipe_member_error(index, DerivedRecipeSourceError::$error {
                            source: Box::new(ModelProjectionError::Domain { source }),
                        }))
                    ),)+
                    _ => Ok(None),
                }
            }

            fn validate_member<A: ResourceAdmission + ?Sized>(
                validation: &mut StoredMemberValidation<'_, '_, '_, '_, '_, A, Self::Error, 11>,
            ) -> Result<Option<Projection>, ModelSourceError<A::Error, Self::Error, EmissionError>> {
                let index = validation.index();
                if Self::MEMBERS.get(index).copied() == Some("bounds") {
                    return validation.validate_identity_bounds().map_err(|failure| {
                        failure.map_domain(|source| recipe_member_error(index, DerivedRecipeSourceError::Field8 {
                            source: Box::new(ModelProjectionError::Domain { source }),
                        }))
                    });
                }
                if Self::MEMBERS.get(index).copied() != Some("artifact") {
                    return Self::project_member(validation.members(), index, None);
                }
                validation.validate_bounded_text::<ArtifactIdentityKind>().map_err(|failure| {
                    failure.map_domain(|source| recipe_member_error(index, DerivedRecipeSourceError::Field7 {
                        source: Box::new(ModelProjectionError::Domain { source }),
                    }))
                })
            }
        }
    };
}

stored_recipe_members! {
    0: "artifact" => project_bounded_text::<ArtifactIdentityKind> => Field7,
    1: "bounds" => project_identity_bounds => Field8,
    2: "decoder" => project_object::<ProviderDescriptor, 6> => Field5,
    3: "identity" => project_object::<CacheIdentity, 3> => Field0,
    4: "load_origin" => project_object::<ProviderDescriptor, 6> => Field4,
    5: "mapping" => project_input_identity => Field3,
    6: "metadata" => project_optional_object::<ProviderDescriptor, 6> => Field6,
    7: "qualification" => project_input_identity => Field9,
    8: "request" => project_object::<AnalysisRequest, 4> => Field1,
    9: "scope" => project_output_scopes => Field10,
    10: "stage" => project_image_stage => Field2,
}

fn recipe_member_error(
    index: usize,
    source: DerivedRecipeSourceError,
) -> ObjectModelError<DerivedRecipeSourceError> {
    ObjectModelError::Members(CollectionSourceError::Element { index, source })
}

impl DerivedRecipe {
    /// The semantic recipe: every fact that decides the output, with the realisation left out.
    #[must_use]
    pub(crate) fn semantic(&self) -> SemanticRecipe {
        SemanticRecipe {
            input: self.request.input,
            stage: self.stage,
            mapping: self.mapping,
            load_origin: ProviderSemantics::of(&self.load_origin),
            decoder: ProviderSemantics::of(&self.decoder),
            metadata: self.metadata.as_ref().map(ProviderSemantics::of),
            request: self.request.clone(),
            bounds: self.bounds.clone(),
            qualification: self.qualification,
            scope: self.scope.clone(),
        }
    }

    /// The realisation that runs this recipe, with the semantics left out.
    #[must_use]
    pub(crate) fn realisation(&self) -> Realisation {
        Realisation::new(
            self.identity.clone(),
            self.artifact.clone(),
            ProviderRealisation::of(&self.load_origin),
            ProviderRealisation::of(&self.decoder),
            self.metadata.as_ref().map(ProviderRealisation::of),
        )
    }

    /// Semantic namespace: the digest of the semantic recipe under its own domain.
    ///
    /// A realisation change keeps the namespace; a change of any semantic fact gives a new one.
    ///
    /// # Errors
    /// Typed encoding refusal.
    pub fn namespace(&self) -> Result<NamespaceId, crate::derived::DerivedError> {
        self.semantic().namespace()
    }
}
