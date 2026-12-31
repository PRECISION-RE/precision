use std::sync::Arc;

use precision_build_provenance::BuildIdentity;
use precision_decoder_iced_x86::IcedDecoder;
use precision_decoder_yaxpeax_x86::YaxpeaxDecoder;
use precision_loader_object::ObjectLoader;
use precision_msvc_pelite::PeliteMsvcMetadata;
use precision_operations::{ANALYSIS_SEMANTICS_VERSION, AnalysisParts};
use precision_reproducibility::ArtifactIdentity;

use super::compiled_identity::compiled_identity;
use super::running_executable::running_executable_artifact;
use crate::error::ApplicationError;

/// The providers of the analysis, attested when the build has an identity.
pub(crate) fn analysis_parts() -> Result<AnalysisParts, ApplicationError> {
    let Some(artifact) = build_artifact()? else {
        return Ok(AnalysisParts::builder()
            .loader(Arc::new(ObjectLoader))
            .primary_decoder(Arc::new(IcedDecoder))
            .secondary_decoder(Arc::new(YaxpeaxDecoder))
            .msvc_metadata(Arc::new(PeliteMsvcMetadata))
            .build());
    };
    Ok(AnalysisParts::builder()
        .loader(Arc::new(ObjectLoader::attested_declaring(
            artifact.clone(),
            Some(ANALYSIS_SEMANTICS_VERSION),
        )?))
        .primary_decoder(Arc::new(IcedDecoder::attested_declaring(
            artifact.clone(),
            Some(ANALYSIS_SEMANTICS_VERSION),
        )?))
        .secondary_decoder(Arc::new(YaxpeaxDecoder))
        .msvc_metadata(Arc::new(PeliteMsvcMetadata::attested_declaring(
            artifact.clone(),
            Some(ANALYSIS_SEMANTICS_VERSION),
        )?))
        .native_analysis_artifact(artifact)
        .build())
}

/// The identity of this build.
fn build_artifact() -> Result<Option<ArtifactIdentity>, ApplicationError> {
    artifact_of(&compiled_identity()?)
}

/// The marker of a package when it is complete, else the digest of the executable.
fn artifact_of(identity: &BuildIdentity) -> Result<Option<ArtifactIdentity>, ApplicationError> {
    let marker = identity
        .artifact()
        .map_err(ApplicationError::BuildIdentity)?;
    if marker.is_some() {
        tracing::debug!(build = ?identity, "compiled production provenance admits analysis caching");
        return Ok(marker);
    }
    let digest = running_executable_artifact();
    if let Some(artifact) = &digest {
        tracing::debug!(
            provenance = ?identity.provenance,
            artifact = artifact.as_str(),
            "the digest of the executable admits analysis caching"
        );
    } else {
        tracing::debug!(provenance = ?identity.provenance, "compiled provenance leaves analysis uncached");
    }
    Ok(digest)
}

#[cfg(test)]
mod tests {
    use precision_build_provenance::constants::{
        BUILD_INSTANCE_BYTES, EXECUTABLE_ARTIFACT_NAMESPACE, WINDOWS_TARGET,
    };

    use super::*;

    #[test]
    fn provider_factory_accepts_raw_and_complete_compiled_provenance() {
        assert!(analysis_parts().is_ok());
    }

    fn artifact_of_marker(marker: &str) -> String {
        let identity = BuildIdentity::from_compiled(marker, WINDOWS_TARGET).unwrap();
        artifact_of(&identity).unwrap().unwrap().as_str().to_owned()
    }

    #[test]
    fn a_malformed_marker_gives_the_digest_of_the_executable() {
        let artifact = artifact_of_marker("bad");
        assert!(
            artifact.starts_with(EXECUTABLE_ARTIFACT_NAMESPACE),
            "{artifact}"
        );
    }

    #[test]
    fn a_complete_marker_stays_the_identity_of_a_package() {
        let marker = "ab".repeat(BUILD_INSTANCE_BYTES);
        let artifact = artifact_of_marker(&marker);
        assert!(artifact.ends_with(&marker), "{artifact}");
        assert!(
            !artifact.starts_with(EXECUTABLE_ARTIFACT_NAMESPACE),
            "{artifact}"
        );
    }
}
