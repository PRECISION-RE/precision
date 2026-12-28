use super::super::constants::REALISATION_DIGEST_DOMAIN;
use super::ProviderRealisation;
use crate::CacheIdentity;
use precision_reproducibility::ArtifactIdentity;

/// The realisation that runs a native recipe: what changes on a rebuild without changing its semantics.
///
/// It holds the cache identity, the production artifact and every provider's exact version and artifact.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub(crate) struct Realisation {
    identity: CacheIdentity,
    artifact: ArtifactIdentity,
    load_origin: ProviderRealisation,
    decoder: ProviderRealisation,
    metadata: Option<ProviderRealisation>,
}

impl Realisation {
    /// Builds the realisation from its parts.
    pub(crate) const fn new(
        identity: CacheIdentity,
        artifact: ArtifactIdentity,
        load_origin: ProviderRealisation,
        decoder: ProviderRealisation,
        metadata: Option<ProviderRealisation>,
    ) -> Self {
        Self {
            identity,
            artifact,
            load_origin,
            decoder,
            metadata,
        }
    }
}

impl Realisation {
    /// Digest of the whole realisation under its own domain, disjoint from the semantic namespace digest.
    ///
    /// # Errors
    /// [`crate::DerivedError`] when the realisation cannot be canonically encoded.
    pub(crate) fn digest(
        &self,
    ) -> Result<precision_claims::RealisationDigest, crate::DerivedError> {
        let encoded = precision_project_format::encode_identity(&(REALISATION_DIGEST_DOMAIN, self))
            .map_err(crate::DerivedError::from)?;
        Ok(precision_claims::RealisationDigest::new(
            precision_binary_model::InputIdentity::of_content(&encoded),
        ))
    }
}
