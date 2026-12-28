//! RTTI method discovery across the metadata provider and recursive decoder.
#![allow(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    reason = "synthetic fixture assertions"
)]

use precision_binary_model::VirtualAddress;
use precision_decoder_iced_x86::IcedDecoder;
use precision_fixtures::msvc_rtti_image;
use precision_loader::Loader;
use precision_loader_object::ObjectLoader;
use precision_msvc_pelite::PeliteMsvcMetadata;
use precision_pass_host::{Pass, PassIdentity};
use precision_resource_bounds::ResourceBounds;
use precision_static_analysis::{EdgeKind, RecursiveAnalysis, SeedOrigin};

#[test]
fn virtual_table_only_methods_are_decoded_with_every_supporting_slot() {
    let bytes = msvc_rtti_image();
    let bounds = ResourceBounds::default();
    let image = ObjectLoader.load(&bytes, &bounds).unwrap();
    let pass = RecursiveAnalysis::builder()
        .identity(PassIdentity::built_in("test-msvc").unwrap())
        .decoder(&IcedDecoder)
        .msvc_metadata(&PeliteMsvcMetadata)
        .image(&image)
        .bytes(&bytes)
        .build();
    let context = precision_fixtures::checked_pass_context(&bounds, pass.resource_declarations());
    let analysis = pass
        .run(&context)
        .unwrap()
        .continue_value()
        .expect("analysis completed");
    assert_eq!(
        analysis
            .functions
            .iter()
            .map(|function| function.entry.get())
            .collect::<Vec<_>>(),
        [0x0040_1000, 0x0040_1020, 0x0040_1030]
    );
    assert!(
        analysis
            .references
            .iter()
            .all(|edge| edge.kind == EdgeKind::Return)
    );
    assert!(analysis.diagnostics.is_empty());
    assert!(analysis.metadata_diagnostics.is_empty());
    assert_eq!(analysis.classes.len(), 1);
    assert_eq!(analysis.virtual_tables.len(), 2);
    let method = &analysis.functions[1];
    assert_eq!(method.blocks[0].end_exclusive.get(), 0x0040_1021);
    assert_eq!(method.evidence.len(), 2);
    assert!(
        method
            .evidence
            .iter()
            .all(|evidence| evidence.origin == SeedOrigin::VirtualTable)
    );
    assert_eq!(
        method
            .evidence
            .iter()
            .map(|evidence| evidence.source)
            .collect::<Vec<_>>(),
        [
            Some(VirtualAddress::new(0x0040_2184)),
            Some(VirtualAddress::new(0x0040_218c))
        ]
    );
}
