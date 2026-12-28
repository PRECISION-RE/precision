use crate::support::{TestOperations, Workspace};
use precision_binary_model::InputIdentity;
use precision_clock::{Clock, SystemClock};
use precision_decoder::Decoder;
use precision_decoder_yaxpeax_x86::YaxpeaxDecoder;
use precision_fixtures::CountingIcedDecoder;
use precision_loader_object::ObjectLoader;
use precision_operations::{AnalysisParts, OperationsConfig, StaticCacheOutcome};
use precision_reproducibility::{ArtifactIdentity, ProviderDescriptor, ProviderReproducibility};
use precision_resource_bounds::ResourceBounds;
use precision_store::{Store, StoreRead};
use precision_store_redb::RedbStore;
use std::sync::{Arc, atomic::AtomicUsize};

/// Witness of the report the analysis published; any other outcome fails the test.
pub(super) fn published_witness(cache: &StaticCacheOutcome) -> InputIdentity {
    let StaticCacheOutcome::Published { witness, .. } = cache else {
        panic!("the analysis must publish its report: {cache:?}");
    };
    *witness
}

pub(super) fn artifact() -> ArtifactIdentity {
    ArtifactIdentity::new("trusted-complete-test-composition-a").unwrap()
}

pub(super) fn descriptor(implementation: &str) -> ProviderDescriptor {
    ProviderDescriptor::compiled(
        "test::decoder",
        "1.0.0",
        ArtifactIdentity::new(implementation).unwrap(),
        &(),
    )
    .unwrap()
}

/// The parts of `decoder`, with the native analysis artifact named `native`.
pub(super) fn parts_with_native_artifact(decoder: Arc<dyn Decoder>, native: &str) -> AnalysisParts {
    AnalysisParts::builder()
        .loader(Arc::new(ObjectLoader::attested(artifact()).unwrap()))
        .primary_decoder(decoder)
        .secondary_decoder(Arc::new(YaxpeaxDecoder))
        .native_analysis_artifact(ArtifactIdentity::new(native).unwrap())
        .build()
}

pub(super) fn parts(decoder: Arc<dyn Decoder>) -> AnalysisParts {
    AnalysisParts::builder()
        .loader(Arc::new(ObjectLoader::attested(artifact()).unwrap()))
        .primary_decoder(decoder)
        .secondary_decoder(Arc::new(YaxpeaxDecoder))
        .native_analysis_artifact(artifact())
        .build()
}

/// Parts of another native analysis artifact: the same namespace, another realisation, so a reopen with them
/// reconstructs the selected outputs.
pub(super) fn changed_build_parts(calls: &Arc<AtomicUsize>) -> AnalysisParts {
    AnalysisParts::builder()
        .loader(Arc::new(ObjectLoader::attested(artifact()).unwrap()))
        .primary_decoder(Arc::new(
            CountingIcedDecoder::builder()
                .calls(Arc::clone(calls))
                .reproducibility(ProviderReproducibility::Attested(descriptor(
                    "trusted-complete-test-decoder-a",
                )))
                .build(),
        ))
        .secondary_decoder(Arc::new(YaxpeaxDecoder))
        .native_analysis_artifact(
            ArtifactIdentity::new("trusted-complete-test-composition-b").unwrap(),
        )
        .build()
}

pub(super) fn counting_parts(calls: &Arc<AtomicUsize>) -> AnalysisParts {
    parts(Arc::new(
        CountingIcedDecoder::builder()
            .calls(Arc::clone(calls))
            .reproducibility(ProviderReproducibility::Attested(descriptor(
                "trusted-complete-test-decoder-a",
            )))
            .build(),
    ))
}

pub(super) fn open(
    workspace: &Workspace,
    parts: AnalysisParts,
    bounds: ResourceBounds,
) -> TestOperations {
    open_with_clock(workspace, parts, bounds, Arc::new(SystemClock))
}

/// Opens the project of `workspace` with its time measured on `clock`.
pub(super) fn open_with_clock(
    workspace: &Workspace,
    parts: AnalysisParts,
    bounds: ResourceBounds,
    clock: Arc<dyn Clock>,
) -> TestOperations {
    workspace.operations_with_clock(
        OperationsConfig::builder().bounds(bounds).build(),
        parts,
        clock,
    )
}

pub(super) fn rows(workspace: &Workspace) -> Vec<precision_store::KeyValue> {
    let store = RedbStore::open(&store_path(workspace)).unwrap();
    store
        .read()
        .unwrap()
        .scan_from(
            precision_journal::constants::CACHE_RESULTS_TABLE,
            &[],
            usize::MAX,
        )
        .unwrap()
}

pub(super) fn store_path(workspace: &Workspace) -> std::path::PathBuf {
    workspace
        .root()
        .join(precision_project::constants::LOCAL_STATE_DIRECTORY)
        .join(precision_project::constants::STORE_FILE_NAME)
}

pub(super) fn native_images() -> Vec<Vec<u8>> {
    let mut strings = precision_fixtures::small_image();
    strings[0x200..0x400].fill(0xcc);
    strings[0x200..0x20b]
        .copy_from_slice(&[0x68, 0x40, 0x10, 0x40, 0, 0xa1, 0x80, 0x10, 0x40, 0, 0xc3]);
    strings[0x240..0x246].copy_from_slice(b"hello\0");
    let unicode: Vec<_> = "世界例"
        .encode_utf16()
        .chain([0])
        .flat_map(u16::to_le_bytes)
        .collect();
    strings[0x280..0x280 + unicode.len()].copy_from_slice(&unicode);
    strings[0x180..0x184].copy_from_slice(&192_u32.to_le_bytes());
    let mut malformed = precision_fixtures::msvc_exceptions_image();
    malformed[0x270..0x27a]
        .copy_from_slice(&[0xb8, 0, 0x22, 0x40, 0, 0xe9, 0x86, 0xff, 0xff, 0xff]);
    malformed[0x600..0x604].copy_from_slice(&0x1993_0522_u32.to_le_bytes());
    malformed[0x604..0x608].copy_from_slice(&(-1_i32).to_le_bytes());
    let mut undecodable = precision_fixtures::small_image();
    undecodable[0x200..0x400].fill(0x66);
    undecodable[0x180..0x184].copy_from_slice(&32_u32.to_le_bytes());
    let mut malformed_seh = precision_fixtures::msvc_seh4_image();
    malformed_seh[0x3b0..0x3b4].copy_from_slice(&(-3_i32).to_le_bytes());
    vec![
        precision_fixtures::small_image(),
        precision_fixtures::import_thunk_image(),
        precision_fixtures::switch_image(),
        precision_fixtures::msvc_rtti_image(),
        precision_fixtures::msvc_object_tables_image(),
        precision_fixtures::msvc_exceptions_image(),
        precision_fixtures::msvc_seh4_image(),
        precision_fixtures::msvc_seh4_helper_image(false),
        precision_fixtures::msvc_seh4_helper_image(true),
        malformed_seh,
        strings,
        malformed,
        undecodable,
    ]
}
