use std::sync::Arc;

use precision_decoder_iced_x86::IcedDecoder;
use precision_decoder_yaxpeax_x86::YaxpeaxDecoder;
use precision_loader_object::ObjectLoader;
use precision_msvc_pelite::PeliteMsvcMetadata;
use precision_operations::{ANALYSIS_SEMANTICS_VERSION, AnalysisParts};

use super::compiled_identity::compiled_identity;
use crate::error::ApplicationError;

pub(crate) fn analysis_parts() -> Result<AnalysisParts, ApplicationError> {
    let identity = compiled_identity()?;
    let artifact = identity
        .artifact()
        .map_err(ApplicationError::BuildIdentity)?;
    if let Some(artifact) = artifact {
        tracing::debug!(build = ?identity, "compiled production provenance admits analysis caching");
        return Ok(AnalysisParts::builder()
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
            .build());
    }
    tracing::debug!(provenance = ?identity.provenance, "compiled provenance leaves analysis uncached");
    Ok(AnalysisParts::builder()
        .loader(Arc::new(ObjectLoader))
        .primary_decoder(Arc::new(IcedDecoder))
        .secondary_decoder(Arc::new(YaxpeaxDecoder))
        .msvc_metadata(Arc::new(PeliteMsvcMetadata))
        .build())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn provider_factory_accepts_raw_and_complete_compiled_provenance() {
        assert!(analysis_parts().is_ok());
    }
}
