use crate::derived::constants::SEMANTIC_NAMESPACE_DOMAIN;
use crate::derived::{DerivedError, ProviderSemantics};
use precision_binary_model::{ImageStage, InputIdentity};
use precision_claims::{AnalysisRequest, NamespaceId, OutputScope};
use precision_resource_bounds::IdentityBounds;
use serde::Serialize;

/// Every fact that decides the analysis output of a native recipe, with no realisation.
///
/// The realisation (artifact, provider versions, cache producer and schemas) is not part of it, so a product
/// release that keeps the semantics keeps the namespace.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct SemanticRecipe {
    pub(crate) input: InputIdentity,
    pub(crate) stage: ImageStage,
    pub(crate) mapping: InputIdentity,
    pub(crate) load_origin: ProviderSemantics,
    pub(crate) decoder: ProviderSemantics,
    pub(crate) metadata: Option<ProviderSemantics>,
    pub(crate) request: AnalysisRequest,
    pub(crate) bounds: IdentityBounds,
    pub(crate) qualification: InputIdentity,
    pub(crate) scope: Vec<OutputScope>,
}

impl SemanticRecipe {
    /// Namespace digest of the semantic recipe under the semantic namespace domain.
    ///
    /// # Errors
    /// Typed encoding refusal.
    pub(crate) fn namespace(&self) -> Result<NamespaceId, DerivedError> {
        Ok(NamespaceId::new(InputIdentity::of_content(
            &precision_project_format::encode_identity(&(SEMANTIC_NAMESPACE_DOMAIN, self))?,
        )))
    }
}
