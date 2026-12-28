//! Automatic scope roots in the original compiler-bound Windows corpus.

use precision_binary_model::VirtualAddress;
use precision_decoder_iced_x86::IcedDecoder;
use precision_fixtures::GENERATED_WINDOWS_CORPUS_ROOT_VARIABLE;
use precision_loader::{LoadedImage, Loader};
use precision_loader_object::ObjectLoader;
use precision_msvc::{Seh4ScopeRequest, probe_seh4_registration};
use precision_msvc_pelite::{PeliteMsvcMetadata, recover_seh4_scope_table};
use precision_pass_host::{Pass, PassBudget, PassIdentity};
use precision_resource_bounds::ResourceBounds;
use precision_static_analysis::RecursiveAnalysis;

fn metadata_context(bounds: &ResourceBounds) -> precision_pass_host::PassContext {
    precision_fixtures::checked_pass_context(
        bounds,
        RecursiveAnalysis::resource_declarations_for(Some(&PeliteMsvcMetadata)),
    )
}

fn corpus_image(
    file: &str,
    expected_hash: &str,
) -> Result<(Vec<u8>, LoadedImage), Box<dyn std::error::Error>> {
    let root = std::env::var(GENERATED_WINDOWS_CORPUS_ROOT_VARIABLE)?;
    let bytes = std::fs::read(
        std::path::PathBuf::from(root)
            .join("generated/msvc-14.50.35717-x86")
            .join(file),
    )?;
    let image = ObjectLoader.load(&bytes, &ResourceBounds::default())?;
    assert_eq!(image.identity().to_string(), expected_hash);
    Ok((bytes, image))
}

#[test]
#[ignore = "requires the pinned generated MSVC Windows corpus"]
fn original_seh_filter_and_handler_are_roots_and_filter_immediates_are_not_entries() {
    let (bytes, image) = corpus_image(
        "flow_debug.exe",
        "d1e901dbb7312f758e92d0faa47d25b7ddd0bcce57dc1425bfea89126f53552e",
    )
    .unwrap();
    let bounds = ResourceBounds::default();
    let context = metadata_context(&bounds);
    let frame = probe_seh4_registration(
        &image,
        &bytes,
        &IcedDecoder,
        VirtualAddress::new(0x0040_1c80),
        &mut PassBudget::new(&context),
    )
    .unwrap()
    .unwrap();
    let request = Seh4ScopeRequest::builder()
        .descriptor(frame.descriptor)
        .observed_states(&[0])
        .build();
    let scope =
        recover_seh4_scope_table(&image, &bytes, &request, &mut PassBudget::new(&context)).unwrap();
    let analysis = RecursiveAnalysis::builder()
        .identity(PassIdentity::built_in("original-seh-scope-roots").unwrap())
        .decoder(&IcedDecoder)
        .msvc_metadata(&PeliteMsvcMetadata)
        .image(&image)
        .bytes(&bytes)
        .build()
        .run(&context)
        .unwrap()
        .continue_value()
        .expect("analysis completed");
    for target in scope
        .records
        .iter()
        .flat_map(|record| [record.filter, record.handler])
        .flatten()
    {
        assert!(
            analysis
                .functions
                .iter()
                .any(|function| function.entry == target),
            "missing scope root {target:?}"
        );
    }
    assert!(
        !analysis
            .functions
            .iter()
            .any(|function| function.entry == VirtualAddress::new(0x0040_1d62)),
        "CMP displacement cannot become an independent ENTER entry"
    );
}

#[test]
#[ignore = "requires the pinned generated MSVC Windows corpus"]
fn original_helper_based_caller_and_its_scope_records_reach_the_same_frontier() {
    let (bytes, image) = corpus_image(
        "flow_ltcg.exe",
        "5ed9848e5c4ba73c1bcb502e70a15468cad7dbc62fad58f63c1247085cd92d17",
    )
    .unwrap();
    let bounds = ResourceBounds::default();
    let context = metadata_context(&bounds);
    let entry = VirtualAddress::new(0x0040_1439);
    let registration = probe_seh4_registration(
        &image,
        &bytes,
        &IcedDecoder,
        entry,
        &mut PassBudget::new(&context),
    )
    .unwrap()
    .unwrap();
    let request = Seh4ScopeRequest::builder()
        .descriptor(registration.descriptor)
        .observed_states(&[0])
        .build();
    let scope =
        recover_seh4_scope_table(&image, &bytes, &request, &mut PassBudget::new(&context)).unwrap();
    let analysis = RecursiveAnalysis::builder()
        .identity(PassIdentity::built_in("original-seh-helper-roots").unwrap())
        .decoder(&IcedDecoder)
        .msvc_metadata(&PeliteMsvcMetadata)
        .image(&image)
        .bytes(&bytes)
        .build()
        .run(&context)
        .unwrap()
        .continue_value()
        .expect("analysis completed");
    let frame = analysis
        .seh_functions
        .iter()
        .find(|frame| frame.registration.entry == entry)
        .expect("original helper frame must be retained");
    assert_eq!(frame.registration, registration);
    assert!(frame.table.observed_states.contains(&0));
    assert_ne!(
        frame.handler_calls,
        Vec::<precision_msvc::SehHandlerCall>::new()
    );
    let caller = analysis
        .functions
        .iter()
        .find(|function| function.entry == entry)
        .unwrap();
    assert!(caller.evidence.iter().any(|evidence| evidence.origin
        == precision_static_analysis::SeedOrigin::SehHelper
        && evidence.source == Some(VirtualAddress::new(0x0040_1a40))));
    for target in scope
        .records
        .iter()
        .flat_map(|record| [record.filter, record.handler])
        .flatten()
    {
        assert!(
            analysis
                .functions
                .iter()
                .any(|function| function.entry == target),
            "missing original helper scope root {target:?}"
        );
    }
}
