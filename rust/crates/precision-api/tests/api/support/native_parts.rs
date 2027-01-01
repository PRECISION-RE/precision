use precision_decoder::Decoder;
use precision_decoder_iced_x86::IcedDecoder;
use precision_decoder_yaxpeax_x86::YaxpeaxDecoder;
use precision_fixtures::{CountingIcedDecoder, ObservedDecoder};
use precision_loader_object::ObjectLoader;
use precision_operations::AnalysisParts;
use precision_reproducibility::{ArtifactIdentity, ProviderDescriptor, ProviderReproducibility};
use std::sync::{Arc, atomic::AtomicUsize};

/// Version the counted test decoder declares.
///
/// A provider's version enters the namespace of a recipe, so a release of the product must not move it.
const COUNTED_DECODER_VERSION: &str = "1";

pub(crate) fn attested_native_parts() -> AnalysisParts {
    let artifact = ArtifactIdentity::new("trusted-api-native-test-composition").unwrap();
    attested_parts(
        Arc::new(IcedDecoder::attested(artifact.clone()).unwrap()),
        artifact,
    )
}

/// Attested parts with the compiler metadata that recovers virtual tables.
pub(crate) fn attested_metadata_native_parts() -> AnalysisParts {
    let artifact = ArtifactIdentity::new("trusted-api-metadata-native-test-composition").unwrap();
    AnalysisParts::builder()
        .loader(Arc::new(ObjectLoader::attested(artifact.clone()).unwrap()))
        .primary_decoder(Arc::new(IcedDecoder::attested(artifact.clone()).unwrap()))
        .secondary_decoder(Arc::new(YaxpeaxDecoder))
        .msvc_metadata(Arc::new(
            precision_msvc_pelite::PeliteMsvcMetadata::attested(artifact.clone()).unwrap(),
        ))
        .native_analysis_artifact(artifact)
        .build()
}

pub(crate) fn counted_attested_native_parts(calls: Arc<AtomicUsize>) -> AnalysisParts {
    let artifact = ArtifactIdentity::new("trusted-api-counted-native-test-composition").unwrap();
    let descriptor = ProviderDescriptor::compiled(
        "test::counted-api-decoder",
        COUNTED_DECODER_VERSION,
        artifact.clone(),
        &(),
    )
    .unwrap();
    let decoder = CountingIcedDecoder::builder()
        .calls(calls)
        .reproducibility(ProviderReproducibility::Attested(descriptor))
        .build();
    attested_parts(Arc::new(decoder), artifact)
}

pub(crate) fn observed_attested_native_parts(
    calls: Arc<AtomicUsize>,
    before_decode: Arc<dyn Fn(usize) + Send + Sync>,
) -> AnalysisParts {
    let artifact = ArtifactIdentity::new("trusted-api-native-test-composition").unwrap();
    let decoder = IcedDecoder::attested(artifact.clone()).unwrap();
    let counted = ObservedDecoder::builder()
        .inner(decoder)
        .calls(calls)
        .before_decode(before_decode)
        .build();
    attested_parts(Arc::new(counted), artifact)
}

fn attested_parts(decoder: Arc<dyn Decoder>, artifact: ArtifactIdentity) -> AnalysisParts {
    AnalysisParts::builder()
        .loader(Arc::new(ObjectLoader::attested(artifact.clone()).unwrap()))
        .primary_decoder(decoder)
        .secondary_decoder(Arc::new(YaxpeaxDecoder))
        .native_analysis_artifact(artifact)
        .build()
}
