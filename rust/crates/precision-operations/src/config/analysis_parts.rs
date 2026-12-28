use std::sync::Arc;

use bon::Builder;
use precision_decoder::Decoder;
use precision_loader::Loader;

/// The connectors the analysis operations run through.
///
/// Operations consume provider interfaces without naming connector crates.
/// Built with [`AnalysisParts::builder`].
#[derive(Debug, Clone, Builder)]
pub struct AnalysisParts {
    /// Reads the image of an input.
    loader: Arc<dyn Loader>,
    /// Sweeps the code, and is the first decoder of a comparison.
    primary_decoder: Arc<dyn Decoder>,
    /// The second decoder of a comparison.
    secondary_decoder: Arc<dyn Decoder>,
    /// Optional MSVC metadata provider selected by the composition root.
    msvc_metadata: Option<Arc<dyn precision_msvc::MsvcMetadata>>,
    /// Complete artifact discriminator covering native analysis, mapping and report codecs.
    native_analysis_artifact: Option<precision_reproducibility::ArtifactIdentity>,
}

impl AnalysisParts {
    pub(crate) fn native_analysis_artifact(
        &self,
    ) -> Option<&precision_reproducibility::ArtifactIdentity> {
        self.native_analysis_artifact.as_ref()
    }
    pub(crate) fn msvc_metadata(&self) -> Option<&dyn precision_msvc::MsvcMetadata> {
        self.msvc_metadata.as_deref()
    }

    pub(crate) fn loader(&self) -> &dyn Loader {
        self.loader.as_ref()
    }

    pub(crate) fn primary_decoder(&self) -> &dyn Decoder {
        self.primary_decoder.as_ref()
    }

    /// The primary decoder for a consumer that keeps it beyond this borrow.
    pub(crate) fn primary_decoder_handle(&self) -> Arc<dyn Decoder> {
        Arc::clone(&self.primary_decoder)
    }

    pub(crate) fn secondary_decoder(&self) -> &dyn Decoder {
        self.secondary_decoder.as_ref()
    }
}
